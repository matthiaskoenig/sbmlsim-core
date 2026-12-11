// The panel endpoint (`panels.mjs`) on the bundle of `fixtures/panel-bundle`: the routes, the
// checks of a simulation, the grid in C order, the shared runs, the abort of a request, a point
// which does not integrate, and the curves with the bits of a simulation on the main thread.
//
// The model of the bundle (`fixtures/panel-bundle/models/*/model.xml`) is compiled by the command
// line when the tests start. Its knobs: `dose`, a range knob in g whose target `dose` is in mg (a
// factor of 1000); `renal`, a range knob without a target, whose parameter `panel_knob__renal`
// the initial assignment of the derived target `k` reads (0 does not integrate); `speed`, a
// choice knob with the target `kbase` and the parameter `panel_knob__speed`. The curve `[A]` is
// delivered in µM (a factor of 1000), `B` as it is; `x` is the time in hours.

import assert from "node:assert/strict";
import { cpSync, readFileSync, writeFileSync } from "node:fs";
import { Worker } from "node:worker_threads";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { after, before, test } from "node:test";

import { createRuntime } from "../loader.mjs";
import {
  CORE_VERSION,
  DEFAULT_LIMITS,
  ENGINE,
  MAX_DRAWS,
  MAX_GRID,
  MAX_KNOBS,
  PANEL_CONTRACT,
  DEADLINE_HEADER,
  canonicalJson,
  createPanelEndpoint,
  knobValues,
  sha256Hex,
  sha256HexFallback,
} from "../panels.mjs";
import { createNoiseMath, predictionBand } from "../noise.mjs";
import { createPool } from "../pool.mjs";
import {
  PANEL_MODEL,
  ROOT,
  fileFetch,
  nodeWorker,
  panelBundle,
  readModel,
  runtimeBytes,
  runtimeUrls,
  tempDir,
} from "./helpers.mjs";

const BASE = "local:toy";

let bundleFile;
let bundle;
let endpoint;
let instance;
const closing = [];

/** An endpoint of the bundle of the tests on worker threads; closed after the tests. */
function create(options = {}) {
  const created = createPanelEndpoint({
    bundle: pathToFileURL(bundleFile),
    runtime: runtimeUrls(),
    workers: 2,
    createWorker: nodeWorker,
    fetch: fileFetch,
    ...options,
  });
  closing.push(created);
  return created;
}

/** Loads the files of the bundle of the tests, its `bundle.json` the given content. */
function bundleFetch(content) {
  return async (url) => (String(url).endsWith("bundle.json") ? new Response(JSON.stringify(content)) : fileFetch(url));
}

/** The status and the parsed body of a request of an endpoint. */
async function call(fetcher, route, init = {}) {
  const response = await fetcher(`${BASE}${route}`, init);
  assert.equal(response.headers.get("content-type"), "application/json");
  return { status: response.status, body: await response.json(), response };
}

/** A simulation of a panel. */
function simulate(fetcher, panel, body = {}, init = {}) {
  return call(fetcher, `/api/models/toy/panels/${encodeURIComponent(panel)}/simulate`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
    ...init,
  });
}

/** The pre-initialization of the bundle at the values of the knobs, sorted by id. */
function preinit({ dose = 0.01, renal = 100, speed = 0.1 } = {}) {
  return [
    ["c", 1.5],
    ["dose", dose * 1000],
    ["kbase", speed],
    ["panel_knob__renal", renal],
    ["panel_knob__speed", speed],
  ];
}

/** The settings of the model of the bundle with its tolerance per state (`A`, then `B`). */
function settings(absolute = { per_state: [1e-14, 1e-10] }) {
  return { ...bundle.models[PANEL_MODEL].settings, absolute_tolerance: absolute };
}

/** A simulation of the bundle on the main thread. */
function mainThread(knobs, absolute) {
  return instance.simulate({
    contract: "simulation/1",
    start: 0,
    end: 30,
    output: { uniform: { steps: 6 } },
    preinit: preinit(knobs),
    changes: [],
    steady_state: null,
    selections: ["B", "[A]"],
    settings: settings(absolute),
  });
}

/** The column of a result, times a factor. */
function column(result, name, factor = 1) {
  const j = result.columns.indexOf(name);
  return Array.from({ length: result.nRows }, (_, r) => result.values[r * result.columns.length + j] * factor);
}

/** The bits of numbers. */
const bits = (numbers) => Array.from(new BigUint64Array(new Float64Array(numbers).buffer));

/**
 * A pool which counts the simulations it is asked for (`asked(n)` resolves once it was asked
 * for `n` of them) and keeps their signals; `hold()` keeps them from starting until
 * `release()`.
 */
async function countingPool() {
  const pool = await createPool({ ...runtimeBytes(), workers: 2, createWorker: nodeWorker });
  const calls = [];
  let gate = Promise.resolve();
  let open = () => {};
  const asking = [];
  return {
    calls,
    asked: (n) => (calls.length >= n ? Promise.resolve() : new Promise((resolve) => asking.push({ n, resolve }))),
    hold() {
      gate = new Promise((resolve) => {
        open = resolve;
      });
    },
    release: () => open(),
    pool: {
      addModel: (...args) => pool.addModel(...args),
      hasModel: (key) => pool.hasModel(key),
      async simulate(key, request, options) {
        calls.push({ request, signal: options?.signal });
        for (const waiting of asking) if (calls.length === waiting.n) waiting.resolve();
        await gate;
        return pool.simulate(key, request, options);
      },
      close: () => pool.close(),
    },
  };
}

/**
 * Waits for the timers and the I/O of a few milliseconds: only before an assertion that
 * something does not happen, which a busy machine can make no less true.
 */
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));

before(async () => {
  bundleFile = panelBundle();
  bundle = JSON.parse(readFileSync(bundleFile, "utf8"));
  endpoint = create();
  const { wasm, json } = readModel(path.join(path.dirname(bundleFile), "models", PANEL_MODEL));
  const runtime = await createRuntime(runtimeBytes());
  instance = await runtime.instantiate(wasm, json);
});

after(() => {
  for (const created of closing) created.close();
});

test("the version of the engine is the one of the package", () => {
  const pkg = JSON.parse(readFileSync(path.join(ROOT, "js", "package.json"), "utf8"));
  assert.equal(CORE_VERSION, pkg.version);
  assert.equal(ENGINE, `sbmlsim-core ${pkg.version}`);
});

test("the limits of a request are the ones of sbmlsim.panel", () => {
  // the declarations of the fixtures which sbmlsim writes (`scripts/panel_fixture.py`) carry
  // `MAX_END`, `MAX_POINTS`, `MAX_KNOBS`, `MAX_GRID` and `MAX_CURVES` of `sbmlsim.panel` as their
  // `limits`; the endpoint has the knobs and the grid of them as the defaults of a declaration
  // without limits, and `MAX_DRAWS` (256 in `sbmlsim.panel`) bounds the draws of a request
  const fixtures = path.join(ROOT, "js", "test", "fixtures");
  let declarations = 0;
  for (const name of ["events-bundle", "lobule-bundle", "protocols-bundle", "equilibrium-bundle"]) {
    const bundle = JSON.parse(readFileSync(path.join(fixtures, name, "bundle.json"), "utf8"));
    for (const answers of Object.values(bundle.answers)) {
      for (const answer of Object.values(answers.panels ?? {})) {
        const { contract, limits } = answer.declaration;
        assert.equal(contract, PANEL_CONTRACT, name);
        assert.equal(limits.knobs, MAX_KNOBS, name);
        assert.equal(limits.grid, MAX_GRID, name);
        declarations += 1;
      }
    }
  }
  assert.ok(declarations > 0);
  assert.deepEqual({ ...DEFAULT_LIMITS }, { knobs: MAX_KNOBS, grid: MAX_GRID });
  assert.equal(MAX_KNOBS, 16);
  assert.equal(MAX_GRID, 64);
  assert.equal(MAX_DRAWS, 256);
});

test("the values of a knob are the ones of Knob.values of sbmlsim", () => {
  const [dose, renal, speed] = bundle.answers[bundle.variant].panels.amount.declaration.axes;
  assert.deepEqual(knobValues(renal, 4), [0, 50, 100, 150]);
  assert.deepEqual(knobValues(renal, 1), [0]);
  assert.deepEqual(knobValues(renal, 2), [0, 150]);
  assert.deepEqual(knobValues(dose), [0.005, 0.01, 0.015, 0.02]);
  // the weighted form keeps a decimal grid exact
  assert.deepEqual(knobValues({ kind: "range", min: 0.2, max: 1.0 }, 5), [0.2, 0.4, 0.6, 0.8, 1.0]);
  assert.deepEqual(knobValues(speed, 7), [0.05, 0.1, 0.2]);
  assert.throws(() => knobValues(renal, 0), /needs a point/);
});

test("the canonical JSON has sorted keys and ASCII only, as the one of sbmlsim, and its sha256", async () => {
  assert.equal(canonicalJson({ b: [1, 0.5, null], a: { d: "µM", c: true } }), '{"a":{"c":true,"d":"\\u00b5M"},"b":[1,0.5,null]}');
  // json.dumps of Python escapes a character outside the BMP as its surrogates
  assert.equal(canonicalJson("\u{1F600}"), '"\\ud83d\\ude00"');
  assert.equal(canonicalJson({ a: undefined, b: 1 }), '{"b":1}');
  assert.equal(await sha256Hex(""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
  assert.equal(await sha256Hex("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
  for (const text of ["", "abc", "µM", "x".repeat(55), "x".repeat(56), "x".repeat(64), "y".repeat(1000)]) {
    assert.equal(sha256HexFallback(text), await sha256Hex(text), `${text.length} characters`);
  }
});

test("the app, the declarations and the data of the bundle", async () => {
  const answers = bundle.answers;
  // a request without a variant answers from the variant of the bundle
  assert.equal(bundle.variant, "default");
  assert.deepEqual(Object.keys(answers), ["default"]);
  for (const query of ["", "?variant=default", "?variant="]) {
    const variant = "default";
    const app = await call(endpoint, `/api/models/toy/app${query}`);
    assert.equal(app.status, 200);
    assert.deepEqual(app.body, answers[variant].app);
    for (const panel of ["amount", "conc"]) {
      const declaration = await call(endpoint, `/api/models/toy/panels/${panel}${query}`);
      assert.equal(declaration.status, 200);
      assert.deepEqual(declaration.body, answers[variant].panels[panel].declaration);
      const data = await call(endpoint, `/api/models/toy/panels/${panel}/data${query}`);
      assert.equal(data.status, 200);
      assert.deepEqual(data.body, answers[variant].panels[panel].data);
    }
  }
  // any URL whose path has /api/, a Request, and an id which is encoded
  const https = await endpoint("https://models.example.org/sub/api/models/toy/panels/amount?x=1#top", {});
  assert.equal((await https.json()).panel.id, "amount");
  const request = await endpoint(new Request("https://models.example.org/api/models/toy/panels/%61mount/data"));
  assert.equal((await request.json()).contract, "paneldata/1");
});

test("the errors of the routes", async () => {
  const expect = async (route, status, detail, init = {}) => {
    const { status: got, body, response } = await call(endpoint, route, init);
    assert.equal(got, status, route);
    assert.equal(typeof body.detail, "string");
    assert.match(body.detail, detail, route);
    return response;
  };
  await expect("/api/models/toy", 404, /^Not Found$/);
  await expect("/api/models/toy/panels/amount/other", 404, /^Not Found$/);
  await expect("/other", 404, /^Not Found$/);
  await expect("/api/models/other/app", 404, /'other' is no model of this service/);
  await expect("/api/models/toy/panels/none", 404, /'none' is no panel of the model 'toy'\.$/);
  await expect("/api/models/toy/panels/none/data?variant=default", 404, /in its variant 'default'/);
  await expect("/api/models/toy/app?variant=female", 422, /no variant 'female'; its variants are \['default'\]/);
  await expect("/api/models/toy/panels/amount?variant=female", 422, /no variant 'female'/);
  await expect(`/api/models/toy/app?variant=${"v".repeat(129)}`, 422, /at most 128 characters/);
  const post = await expect("/api/models/toy/app", 405, /^Method Not Allowed$/, { method: "POST", body: "{}" });
  assert.equal(post.headers.get("allow"), "GET");
  const get = await expect("/api/models/toy/panels/amount/simulate", 405, /^Method Not Allowed$/);
  assert.equal(get.headers.get("allow"), "POST");
  // a model without an app
  const appless = create({
    fetch: async (url) => {
      if (!String(url).endsWith("bundle.json")) return fileFetch(url);
      const data = structuredClone(bundle);
      for (const answer of Object.values(data.answers)) answer.app = null;
      return new Response(JSON.stringify(data));
    },
  });
  const none = await call(appless, "/api/models/toy/app");
  assert.equal(none.status, 404);
  assert.match(none.body.detail, /declares no app/);
  // a bundle which does not load, and loads at the next request when it is there
  let present = false;
  const later = create({ fetch: (url) => (present ? fileFetch(url) : Promise.resolve(new Response("", { status: 404 }))) });
  const missing = await call(later, "/api/models/toy/app");
  assert.equal(missing.status, 500);
  assert.match(missing.body.detail, /could not be loaded: .*answers 404/);
  present = true;
  assert.equal((await call(later, "/api/models/toy/app")).status, 200);
  // a bundle of another contract
  const other = create({ fetch: async () => new Response(JSON.stringify({ contract: "panelbundle/1" })) });
  assert.match((await call(other, "/api/models/toy/app")).body.detail, /of the contract panelbundle\/1, not panelbundle\/8/);
  // a bundle of `panelbundle/5`, which carries the answers of the default variant under "" as well
  const five = structuredClone(bundle);
  delete five.variant;
  five.contract = "panelbundle/5";
  five.answers = { "": five.answers.default, ...five.answers };
  const refusedFive = await call(create({ fetch: bundleFetch(five) }), "/api/models/toy/app");
  assert.equal(refusedFive.status, 500);
  assert.match(refusedFive.body.detail, /of the contract panelbundle\/5, not panelbundle\/8/);
  // a bundle of `panelbundle/6`, whose runs carry no seed for an endpoint to draw from
  const six = structuredClone(bundle);
  six.contract = "panelbundle/6";
  const refusedSix = await call(create({ fetch: bundleFetch(six) }), "/api/models/toy/app");
  assert.equal(refusedSix.status, 500);
  assert.match(refusedSix.body.detail, /of the contract panelbundle\/6, not panelbundle\/8/);
  // a bundle of `panelbundle/7`, whose runs carry no noise of a fitted error model
  const seven = structuredClone(bundle);
  seven.contract = "panelbundle/7";
  const refusedSeven = await call(create({ fetch: bundleFetch(seven) }), "/api/models/toy/app");
  assert.equal(refusedSeven.status, 500);
  assert.match(refusedSeven.body.detail, /of the contract panelbundle\/7, not panelbundle\/8/);
  // a declaration of a panel of another contract, e.g. `panel/1` without its bands
  const old = create({
    fetch: async (url) => {
      if (!String(url).endsWith("bundle.json")) return fileFetch(url);
      const data = structuredClone(bundle);
      data.answers[data.variant].panels.amount.declaration.contract = "panel/1";
      return new Response(JSON.stringify(data));
    },
  });
  for (const [route, init] of [
    ["/api/models/toy/panels/amount", {}],
    ["/api/models/toy/panels/amount/simulate", { method: "POST", body: JSON.stringify({ values: {} }) }],
  ]) {
    const refused = await call(old, route, init);
    assert.equal(refused.status, 500, route);
    assert.match(refused.body.detail, /the panel amount is declared in the contract panel\/1, not panel\/2/, route);
  }
});

test("a bundle whose variant is missing or none of its answers is refused", async () => {
  const broken = async (change, detail) => {
    const data = structuredClone(bundle);
    change(data);
    const { status, body } = await call(create({ fetch: bundleFetch(data) }), "/api/models/toy/panels/amount");
    assert.equal(status, 500);
    assert.match(body.detail, detail);
  };
  await broken((data) => delete data.variant, /names no variant whose answers a request without a variant gets/);
  await broken((data) => (data.variant = ""), /names no variant/);
  await broken((data) => (data.variant = 3), /names no variant/);
  await broken((data) => (data.variant = "female"), /the variant 'female' of the bundle has no answers; its variants are \['default'\]/);
  await broken((data) => (data.variant = "constructor"), /the variant 'constructor' of the bundle has no answers/);
  await broken((data) => (data.answers[""] = data.answers.default), /answers of the key "", which a request without a variant gets from its variant 'default'/);
  await broken((data) => (data.answers = null), /the bundle has no answers/);
  // a variant of the query which is a property of every object is no variant of the bundle
  const { status, body } = await call(endpoint, "/api/models/toy/app?variant=constructor");
  assert.equal(status, 422);
  assert.match(body.detail, /no variant 'constructor'; its variants are \['default'\]/);
});

test("a simulation at the defaults has the bits of the main thread", async () => {
  const { status, body } = await simulate(endpoint, "amount");
  assert.equal(status, 200);
  const run = bundle.answers[bundle.variant].panels.amount.run;
  assert.equal(body.contract, "panel/2");
  assert.deepEqual(body.x, run.x);
  assert.deepEqual(body.dims, []);
  assert.deepEqual(body.units, { x: "hr", B: "mmol" });
  assert.deepEqual(body.status, { ok: true, points: 1, failed: [] });
  assert.deepEqual(Object.keys(body.curves), ["B"]);
  assert.equal(body.curves.B.length, 1);
  const expected = mainThread({});
  assert.deepEqual(bits(body.curves.B[0]), bits(column(expected, "B")));
  // the tolerance per state is the one the endpoint gives the engine: the scalar one differs
  assert.notDeepEqual(bits(column(mainThread({}, { scalar: 1e-10 }), "B")), bits(column(expected, "B")));
  const { provenance } = body;
  assert.deepEqual(
    { ...provenance, seconds: 0, created: "" },
    { model: "toy", panel: "amount", model_sha256: run.model_sha256, variant: "default", engine: ENGINE, sbmlsim: "0.24.1.dev0", seconds: 0, created: "" },
  );
  assert.ok(provenance.seconds >= 0);
  assert.ok(!Number.isNaN(Date.parse(provenance.created)));
  assert.match(body.spec_hash, /^[0-9a-f]{64}$/);
  // the curve of [A] in µM
  const conc = await simulate(endpoint, "conc", { values: { dose: 0.02 } });
  assert.deepEqual(conc.body.units, { x: "hr", "[A]": "µM" });
  assert.deepEqual(bits(conc.body.curves["[A]"][0]), bits(column(mainThread({ dose: 0.02 }), "[A]", 1000)));
});

test("the spec hash is the one of the resolved request", async () => {
  const hash = async (body, panel = "amount") => (await simulate(endpoint, panel, body)).body.spec_hash;
  const defaults = await hash({});
  assert.equal(await hash({ values: { dose: 0.01, renal: 100, speed: 0.1 } }), defaults);
  assert.notEqual(await hash({ variant: "default" }), defaults);
  assert.notEqual(await hash({ values: { dose: 0.02 } }), defaults);
  assert.notEqual(await hash({}, "conc"), defaults);
  // a value of a knob of the grid is not part of it
  assert.equal(await hash({ grid: { dose: 2 }, values: { dose: 0.02 } }), await hash({ grid: { dose: 2 } }));
});

test("a grid over two knobs spans their product in C order", async () => {
  const { status, body } = await simulate(endpoint, "amount", { grid: { speed: 3, dose: 2 }, values: { renal: 50 } });
  assert.equal(status, 200);
  // the axes in the order of the knobs of the declaration, whatever the order of the body
  assert.deepEqual(body.dims, [
    { id: "dose", label: "Dose", unit: "g", values: [0.005, 0.02] },
    { id: "speed", label: "Speed", unit: "1/min", values: [0.05, 0.1, 0.2] },
  ]);
  assert.deepEqual(body.status, { ok: true, points: 6, failed: [] });
  assert.equal(body.curves.B.length, 6);
  let index = 0;
  for (const dose of [0.005, 0.02]) {
    for (const speed of [0.05, 0.1, 0.2]) {
      const expected = column(mainThread({ dose, speed, renal: 50 }), "B");
      assert.deepEqual(bits(body.curves.B[index]), bits(expected), `point ${index}`);
      index += 1;
    }
  }
});

test("a grid of values runs those values, as a scan of a page asks for them", async () => {
  const { status, body } = await simulate(endpoint, "amount", { grid: { speed: [0.2, 0.05], dose: [0.0125, 0.005] }, values: { renal: 50 } });
  assert.equal(status, 200);
  // the axes in the order of the knobs, each of its values in the order they were given
  assert.deepEqual(body.dims, [
    { id: "dose", label: "Dose", unit: "g", values: [0.0125, 0.005] },
    { id: "speed", label: "Speed", unit: "1/min", values: [0.2, 0.05] },
  ]);
  assert.deepEqual(body.status, { ok: true, points: 4, failed: [] });
  let index = 0;
  for (const dose of [0.0125, 0.005]) {
    for (const speed of [0.2, 0.05]) {
      const expected = column(mainThread({ dose, speed, renal: 50 }), "B");
      assert.deepEqual(bits(body.curves.B[index]), bits(expected), `point ${index}`);
      index += 1;
    }
  }
  // the values a count gives are the grid of the count, another request of the same curves
  const counted = await simulate(endpoint, "amount", { grid: { speed: 3 } });
  const given = await simulate(endpoint, "amount", { grid: { speed: [0.05, 0.1, 0.2] } });
  assert.deepEqual(given.body.curves, counted.body.curves);
  assert.notEqual(given.body.spec_hash, counted.body.spec_hash);
});

test("a point which does not integrate is a row of null", async () => {
  const { status, body } = await simulate(endpoint, "conc", { grid: { dose: 2, renal: 4 } });
  assert.equal(status, 200);
  assert.deepEqual(body.dims[1].values, [0, 50, 100, 150]);
  assert.deepEqual(body.status, { ok: false, points: 8, failed: [0, 4] });
  for (const [i, row] of body.curves["[A]"].entries()) {
    if (i % 4 === 0) assert.deepEqual(row, Array(7).fill(null));
    else assert.ok(row.every((value) => typeof value === "number"), `point ${i}`);
  }
  const single = await simulate(endpoint, "conc", { values: { renal: 0 } });
  assert.deepEqual(single.body.status, { ok: false, points: 1, failed: [0] });
});

test("a simulation is checked as the service checks it", async () => {
  const refused = async (body, detail, panel = "amount") => {
    const answer = await call(endpoint, `/api/models/toy/panels/${panel}/simulate`, { method: "POST", body: typeof body === "string" ? body : JSON.stringify(body) });
    assert.equal(answer.status, 422, JSON.stringify(body));
    assert.match(answer.body.detail, detail, JSON.stringify(body));
  };
  await refused({ values: { volume: 1 } }, /^\['volume'\] are no knobs of the panel 'amount', which has \['dose', 'renal', 'speed'\]\.$/);
  await refused({ grid: { volume: 2 } }, /\['volume'\] are no knobs/);
  await refused({ values: { dose: 0.5 } }, /The value 0.5 of the knob 'dose' of the panel 'amount' is outside the bounds \[0.005, 0.02\]/);
  await refused({ values: { speed: 0.3 } }, /is none of the choices \[0.05, 0.1, 0.2\]/);
  await refused({ grid: { speed: 2 } }, /A grid of 2 points over the knob 'speed' .* runs its 3 choices/);
  await refused({ grid: { dose: [0.005, 0.5] } }, /The value 0.5 of the grid over the knob 'dose' of the panel 'amount' is outside the bounds \[0.005, 0.02\]/);
  await refused({ grid: { speed: [0.05, 0.3] } }, /The value 0.3 of the grid over the knob 'speed' .* is none of the choices/);
  await refused({ grid: { dose: [0.01, 0.005, 0.01] } }, /gives the values \[0.01\] twice; a grid runs a value once/);
  await refused({ grid: { dose: [] } }, /no list of finite numbers of at least one/);
  await refused({ grid: { dose: [0.01, "x"] } }, /no list of finite numbers/);
  await refused({ grid: { dose: Array.from({ length: 65 }, (_, i) => 0.005 + i * 1e-5) } }, /The grid of 65 points over the knob 'dose' is over the limit of 64 points/);
  await refused({ grid: { dose: 0 } }, /no whole number of at least 1/);
  await refused({ grid: { dose: 1.5 } }, /no whole number/);
  await refused({ grid: { dose: 65 } }, /over the limit of 64 points/);
  await refused({ grid: { dose: 8, renal: 9 } }, /The grid of 72 points is over the limit of 64 points/);
  await refused({ values: { dose: "1" } }, /no finite number/);
  await refused({ values: [] }, /no mapping of knob ids/);
  await refused({ values: Object.fromEntries(Array.from({ length: 9 }, (_, i) => [`k${i}`, 1])) }, /names 9 knobs, over the limit of 8/);
  await refused({ values: { ["k".repeat(129)]: 1 } }, /longer than 128 characters/);
  await refused({ points: 3 }, /unknown fields \['points'\]/);
  await refused({ variant: "female" }, /no variant 'female'/);
  await refused({ variant: 3 }, /no text/);
  await refused("{", /no JSON/);
  await refused("[]", /no JSON object/);
  // a value of a range knob between its stops, and a renal function at a named stop
  assert.equal((await simulate(endpoint, "amount", { values: { renal: 37.5 } })).status, 200);
  assert.equal((await simulate(endpoint, "amount", { values: { renal: 30 } })).status, 200);
  const unknownPanel = await simulate(endpoint, "none");
  assert.equal(unknownPanel.status, 404);
});

test("the panels of one state share one run", async () => {
  const { pool, calls } = await countingPool();
  const shared = create({ pool });
  closing.push(pool);
  // two panels at once: one run in flight
  const [amount, conc] = await Promise.all([
    simulate(shared, "amount", { grid: { dose: 2 } }),
    simulate(shared, "conc", { grid: { dose: 2 } }),
  ]);
  assert.equal(amount.status, 200);
  assert.equal(conc.status, 200);
  assert.equal(calls.length, 2);
  // the run of the selections of the model, sorted by id, with the tolerance per state
  assert.deepEqual(calls[0].request.selections, ["B", "[A]"]);
  assert.deepEqual(calls[0].request.preinit, preinit({ dose: 0.005 }));
  assert.deepEqual(calls[0].request.settings.absolute_tolerance, { per_state: [1e-14, 1e-10] });
  assert.deepEqual(calls[0].request.output, { uniform: { steps: 6 } });
  // a run which finished is kept: the same state again, also by its explicit values
  await simulate(shared, "conc", { grid: { dose: 2 }, values: { renal: 100 } });
  assert.equal(calls.length, 2);
  // another state is another run
  await simulate(shared, "amount", { values: { dose: 0.02 } });
  assert.equal(calls.length, 3);
  // the curves of the panels are the ones of their own runs
  assert.deepEqual(bits(amount.body.curves.B[1]), bits(column(mainThread({ dose: 0.02 }), "B")));
  // closing the endpoint leaves a pool it was given open
  shared.close();
  assert.equal((await simulate(shared, "amount", { values: { dose: 0.015 } })).status, 200);
});

test("a request which aborts is rejected and its run is dropped when nobody waits for it", async () => {
  const { pool, calls, asked, hold, release } = await countingPool();
  const shared = create({ pool });
  closing.push(pool);
  await simulate(shared, "amount"); // loads the model
  // one request which aborts alone: its points are dropped
  calls.length = 0;
  hold();
  const controller = new AbortController();
  const aborted = simulate(shared, "amount", { grid: { dose: 8, renal: 8 } }, { signal: controller.signal });
  await asked(64);
  assert.equal(calls.length, 64);
  controller.abort();
  await assert.rejects(aborted, { name: "AbortError" });
  assert.ok(calls.every((c) => c.signal.aborted));
  release();
  // the same state again is a new run
  calls.length = 0;
  const again = await simulate(shared, "amount", { grid: { dose: 8, renal: 8 } });
  assert.equal(again.body.status.points, 64);
  assert.deepEqual(again.body.status.failed, [0, 8, 16, 24, 32, 40, 48, 56]);
  assert.equal(calls.length, 64);
  assert.ok(calls.every((c) => !c.signal.aborted));
  // two requests of one run, one aborts: the other gets its answer. The one which stays asks
  // first, so that the run is its own however late the other one joins it.
  calls.length = 0;
  hold();
  const first = new AbortController();
  const staying = simulate(shared, "conc", { grid: { dose: 4, renal: 8 } });
  const waiting = simulate(shared, "amount", { grid: { dose: 4, renal: 8 } }, { signal: first.signal });
  await asked(32);
  first.abort(new Error("superseded"));
  await assert.rejects(waiting, /superseded/);
  release();
  assert.equal((await staying).body.status.points, 32);
  assert.equal(calls.length, 32);
  assert.ok(calls.every((c) => !c.signal.aborted));
  // a signal which aborted before
  await assert.rejects(simulate(shared, "amount", {}, { signal: AbortSignal.abort() }), { name: "AbortError" });
});

test("failed runs are not retained and completed runs obey the entry cap", async () => {
  const { pool, calls } = await countingPool();
  const bounded = create({ pool, maxRunEntries: 1 });
  closing.push(pool);
  await simulate(bounded, "amount", { values: { renal: 0 } });
  await simulate(bounded, "amount", { values: { renal: 0 } });
  assert.equal(calls.length, 2);
  calls.length = 0;
  await simulate(bounded, "amount", { values: { dose: 0.01 } });
  await simulate(bounded, "amount", { values: { dose: 0.02 } });
  await simulate(bounded, "amount", { values: { dose: 0.02 } });
  assert.equal(calls.length, 2);
  await simulate(bounded, "amount", { values: { dose: 0.01 } });
  assert.equal(calls.length, 3);
});

test("panel cache byte budget charges keys and metadata", async () => {
  const { pool, calls } = await countingPool();
  // The numeric buffers fit, but the metadata charge prevents retention.
  const bounded = create({ pool, maxRunBytes: 200 });
  closing.push(pool);
  await simulate(bounded, "amount");
  await simulate(bounded, "amount");
  assert.equal(calls.length, 2);
});

test("panel runs beyond the count cap wait for a run to finish instead of being refused", async () => {
  const { pool, calls, asked, hold, release } = await countingPool();
  const bounded = create({ pool, maxInflightRuns: 1 });
  closing.push(pool);
  await simulate(bounded, "amount");
  calls.length = 0;
  hold();
  const running = simulate(bounded, "amount", { values: { dose: 0.02 } });
  await asked(1);
  assert.equal(calls.length, 1);
  // a second run waits for the first, and a request of it joins it while it waits
  const waiting = simulate(bounded, "amount", { values: { dose: 0.015 } });
  const joining = simulate(bounded, "conc", { values: { dose: 0.015 } });
  // a waiting run whose every request aborted leaves the queue and is never simulated
  const controller = new AbortController();
  const dropped = simulate(bounded, "amount", { values: { dose: 0.005 } }, { signal: controller.signal });
  await settle();
  assert.equal(calls.length, 1);
  controller.abort();
  await assert.rejects(dropped, { name: "AbortError" });
  release();
  assert.equal((await running).status, 200);
  assert.equal((await waiting).status, 200);
  assert.equal((await joining).status, 200);
  assert.equal(calls.length, 2);
  assert.deepEqual(
    calls.map((c) => c.request.preinit.find(([id]) => id === "dose")[1]),
    [20, 15],
  );
});

/**
 * A copy of the bundle of the tests whose panel `amount` carries a sample of `n` draws (`c`
 * spread over [1.2, 1.8], every one of which integrates); gives the path of its `bundle.json`.
 */
function drawsBundle(n) {
  const dir = tempDir(`sbmlsim-core-panel-draws-${n}-`);
  cpSync(path.dirname(bundleFile), dir, { recursive: true });
  const data = JSON.parse(readFileSync(bundleFile, "utf8"));
  for (const answers of Object.values(data.answers)) {
    const uncertainty = answers.panels?.amount?.run.uncertainty;
    if (!uncertainty) continue;
    uncertainty.max_draws = n;
    uncertainty.draws = Array.from({ length: n }, (_, k) => [1.2 + (0.6 * ((k * 37) % n)) / n, 100]);
  }
  const file = path.join(dir, "bundle.json");
  writeFileSync(file, JSON.stringify(data));
  return file;
}

/**
 * A pool of the tests which takes at most `maxQueuedJobs` waiting jobs, as `createPool` does,
 * and records the most jobs it held at once.
 */
async function boundedPool(maxQueuedJobs) {
  const pool = await createPool({ ...runtimeBytes(), workers: 2, createWorker: nodeWorker, maxQueuedJobs });
  const counts = { held: 0, most: 0, total: 0 };
  return {
    counts,
    pool: {
      maxQueuedJobs: pool.maxQueuedJobs,
      addModel: (...args) => pool.addModel(...args),
      hasModel: (key) => pool.hasModel(key),
      async simulate(key, request, options) {
        counts.held += 1;
        counts.total += 1;
        counts.most = Math.max(counts.most, counts.held);
        try {
          return await pool.simulate(key, request, options);
        } finally {
          counts.held -= 1;
        }
      },
      close: () => pool.close(),
    },
  };
}

test("a band of 64 draws over a grid runs more simulations than the queue of the pool takes", async () => {
  // the band of pkdb_models#626: 19 points of 64 draws are 1216 simulations, more than the 1024
  // of the queue of a pool, which refused the request before 0.63.1
  const { pool, counts } = await boundedPool(1024);
  closing.push(pool);
  const banded = create({ pool, bundle: pathToFileURL(drawsBundle(64)) });
  const { status, body } = await simulate(banded, "amount", { grid: { dose: 19 }, draws: 64 });
  assert.equal(status, 200, body.detail);
  assert.equal(body.uncertainty.draws, 64);
  assert.deepEqual(body.uncertainty.failed, []);
  assert.equal(body.uncertainty.band.B.length, 19);
  assert.equal(counts.total, 19 + 19 * 64);
  assert.ok(counts.most <= 256, `${counts.most} simulations at once`);
  // the band of a point of the grid is the band of that point alone, bit for bit
  const doses = knobValues(bundle.answers[bundle.variant].panels.amount.declaration.axes[0], 19);
  for (const point of [0, 7, 18]) {
    const alone = await simulate(banded, "amount", { values: { dose: doses[point] }, draws: 64 });
    assert.equal(alone.body.uncertainty.curves.B.length, 64);
    for (const end of ["low", "high"]) {
      assert.deepEqual(bits(body.uncertainty.band.B[point][end]), bits(alone.body.uncertainty.band.B[0][end]), `${end} of ${point}`);
    }
  }
});

test("a band of 256 draws, the most of the declaration, runs on a pool of a small queue", async () => {
  // a pool which takes 8 jobs: the endpoint hands it no more than that, the others wait in it
  const { pool, counts } = await boundedPool(8);
  closing.push(pool);
  const banded = create({ pool, bundle: pathToFileURL(drawsBundle(MAX_DRAWS)) });
  const one = await simulate(banded, "amount", { draws: 256 });
  assert.equal(one.status, 200, one.body.detail);
  assert.equal(one.body.uncertainty.draws, 256);
  assert.equal(one.body.uncertainty.curves.B.length, 256);
  const grid = await simulate(banded, "amount", { grid: { dose: 4 }, draws: 256 });
  assert.equal(grid.status, 200, grid.body.detail);
  assert.equal(grid.body.uncertainty.band.B.length, 4);
  assert.deepEqual(grid.body.uncertainty.failed, []);
  assert.ok(counts.most <= 8, `${counts.most} simulations at once`);
  // two endpoints of one pool share its slots
  const other = create({ pool, bundle: pathToFileURL(drawsBundle(MAX_DRAWS)) });
  const both = await Promise.all([
    simulate(banded, "amount", { grid: { dose: 3 }, draws: 200 }),
    simulate(other, "amount", { grid: { dose: 3 }, draws: 200 }),
  ]);
  assert.deepEqual(both.map((answer) => answer.status), [200, 200]);
  assert.ok(counts.most <= 8, `${counts.most} simulations at once`);
});

test("a refusal of the endpoint carries its reason in its body and reports a failure of its own", async () => {
  // a request the declaration does not allow is a 422 with the reason
  const over = await simulate(endpoint, "amount", { draws: 5 });
  assert.equal(over.status, 422);
  assert.equal(over.body.detail, "The panel 'amount' carries 4 draws of its uncertainty, 5 were asked for.");
  // a bundle the endpoint does not run (a sample of more than MAX_DRAWS) is a 500 with the
  // reason, which `onError` gets as well
  const reported = [];
  const refusing = create({ bundle: pathToFileURL(drawsBundle(MAX_DRAWS + 1)), onError: (failure) => reported.push(failure) });
  const refused = await simulate(refusing, "amount", { draws: 2 });
  assert.equal(refused.status, 500);
  assert.equal(
    refused.body.detail,
    `The panel 'amount' of the model 'toy' did not run: the panel amount carries ${MAX_DRAWS + 1} draws of its uncertainty, more than ${MAX_DRAWS}`,
  );
  assert.deepEqual(reported, [{ status: 500, detail: refused.body.detail, url: `${BASE}/api/models/toy/panels/amount/simulate` }]);
  // a 422 is the answer to the request and no failure of the endpoint: nothing is reported
  await simulate(refusing, "amount", { values: { dose: 1 } });
  assert.equal(reported.length, 1);
  assert.throws(() => create({ onError: "log" }), /onError must be a function or null/);
});

test("the draws of the uncertainty of a panel are run and answered as a band", async () => {
  /** A simulation on the main thread with the parameters of one draw set. */
  const drawn = (c, renal = 100) =>
    instance.simulate({
      contract: "simulation/1",
      start: 0,
      end: 30,
      output: { uniform: { steps: 6 } },
      preinit: [
        ["c", c],
        ["dose", 10],
        ["kbase", 0.1],
        ["panel_knob__renal", renal],
        ["panel_knob__speed", 0.1],
      ],
      changes: [],
      steady_state: null,
      selections: ["B", "[A]"],
      settings: settings(),
    });
  /** The percentile of a sample, the linear interpolation of its order statistics. */
  const percentileOf = (sample, share) => {
    const sorted = [...sample].sort((a, b) => a - b);
    const at = share * (sorted.length - 1);
    const low = Math.floor(at);
    return sorted[low] + (at - low) * (sorted[Math.ceil(at)] - sorted[low]);
  };

  // a request which asks for no draw pays for none: no band and nothing extra was run
  const plain = await simulate(endpoint, "amount");
  assert.equal(plain.body.uncertainty, undefined);

  const { status, body } = await simulate(endpoint, "amount", { draws: 2 });
  assert.equal(status, 200);
  assert.equal(body.uncertainty.draws, 2);
  assert.equal(body.uncertainty.fit, "fit toy");
  assert.equal(body.uncertainty.level, 0.9);
  assert.deepEqual(body.uncertainty.failed, []);
  // a run of one point carries the curve of every draw, in the order of the sample
  assert.equal(body.uncertainty.curves.B.length, 2);
  const first = column(drawn(1.2), "B");
  const second = column(drawn(1.8), "B");
  assert.deepEqual(bits(body.uncertainty.curves.B[0]), bits(first));
  assert.deepEqual(bits(body.uncertainty.curves.B[1]), bits(second));
  // the band is the percentiles of that sample, time by time
  const band = body.uncertainty.band.B[0];
  assert.equal(band.low.length, bundle.answers[bundle.variant].panels.amount.run.x.length);
  for (let t = 0; t < band.low.length; t += 1) {
    const sample = [first[t], second[t]];
    assert.equal(band.low[t], percentileOf(sample, 0.05));
    assert.equal(band.high[t], percentileOf(sample, 0.95));
    assert.ok(band.low[t] <= band.high[t]);
  }
});

test("a curve of a fitted error model carries the prediction band of its observations", async () => {
  // the recipe of the panel carries the noise of the curve B, a log error model of its group
  const data = JSON.parse(readFileSync(bundleFile, "utf8"));
  const noise = { kind: "log", a: 0, b: 0, s: 0.3, group: "B", fit: "fit toy" };
  data.answers[data.variant].panels.amount.run.uncertainty.noise = { B: noise };
  const noisy = create({ fetch: bundleFetch(data) });
  const math = await createNoiseMath(runtimeBytes().mathlib);

  // a request without draws gets no band of either kind
  assert.equal((await simulate(noisy, "amount")).body.uncertainty, undefined);

  const { status, body } = await simulate(noisy, "amount", { draws: 2 });
  assert.equal(status, 200);
  assert.deepEqual(body.uncertainty.noise, { B: noise });
  // the band of the draws stays as it was, the prediction band is the one of the kernel over
  // the curves of the draws, by its bits
  const plain = await simulate(endpoint, "amount", { draws: 2 });
  assert.deepEqual(body.uncertainty.band, plain.body.uncertainty.band);
  assert.deepEqual(plain.body.uncertainty.noise, {});
  assert.deepEqual(plain.body.uncertainty.prediction, {});
  const level = body.uncertainty.level;
  const [low, high] = predictionBand(noise, body.uncertainty.curves.B, [(1 - level) / 2, (1 + level) / 2], math);
  assert.equal(body.uncertainty.prediction.B.length, 1);
  const prediction = body.uncertainty.prediction.B[0];
  assert.deepEqual(prediction, { low, high });
  // the observations spread around the curves of the draws: the prediction band holds the band
  // of the draws where the curves are positive
  const band = body.uncertainty.band.B[0];
  for (let t = 0; t < band.low.length; t += 1) {
    if (band.low[t] > 0) {
      assert.ok(prediction.low[t] < band.low[t] && band.high[t] < prediction.high[t], `time ${t}`);
    } else {
      assert.equal(prediction.low[t], null);
    }
  }

  // over a grid every point has its own
  const grid = await simulate(noisy, "amount", { draws: 2, grid: { dose: 2 } });
  assert.equal(grid.status, 200);
  assert.equal(grid.body.uncertainty.prediction.B.length, 2);

  // a noise of a curve the panel has not, or of no error model, is a bundle sbmlsim does not write
  for (const wrong of [{ X: noise }, { B: { ...noise, kind: "poisson" } }, { B: { ...noise, s: -1 } }]) {
    data.answers[data.variant].panels.amount.run.uncertainty.noise = wrong;
    const broken = create({ fetch: bundleFetch(structuredClone(data)), onError: null });
    const answer = await simulate(broken, "amount", { draws: 2 });
    assert.equal(answer.status, 500, JSON.stringify(wrong));
  }
});

test("a draw which does not integrate is left out of the band and counted", async () => {
  // the fourth draw of the sample sets the renal function to 0, which makes k infinite
  const { body } = await simulate(endpoint, "amount", { draws: 4 });
  assert.equal(body.uncertainty.draws, 4);
  assert.deepEqual(body.uncertainty.failed, [3]);
  assert.equal(body.uncertainty.curves.B.length, 4);
  assert.deepEqual(
    body.uncertainty.curves.B[3],
    bundle.answers[bundle.variant].panels.amount.run.x.map(() => null),
  );
  // the band of the three which integrated, which the curve of the panel lies inside
  const band = body.uncertainty.band.B[0];
  const nominal = body.curves.B[0];
  for (let t = 1; t < band.low.length; t += 1) {
    assert.ok(band.low[t] < nominal[t], `the low end at ${t}`);
    assert.ok(band.high[t] > nominal[t], `the high end at ${t}`);
  }
  // the run itself integrated: the draws are no point of the grid
  assert.deepEqual(body.status, { ok: true, points: 1, failed: [] });
});

test("a band travels for every point of a grid, and the draws themselves for one point alone", async () => {
  const { body } = await simulate(endpoint, "amount", { grid: { dose: 2 }, draws: 2 });
  assert.equal(body.uncertainty.draws, 2);
  assert.equal(body.uncertainty.band.B.length, 2);
  assert.equal(body.uncertainty.curves, undefined);
  // the band of a point is around the curve of that point, and a larger dose is a larger band
  for (const [point, row] of body.curves.B.entries()) {
    const band = body.uncertainty.band.B[point];
    for (let t = 1; t < row.length; t += 1) {
      assert.ok(band.low[t] <= row[t] && row[t] <= band.high[t], `the point ${point} at ${t}`);
    }
  }
  assert.ok(body.uncertainty.band.B[1].high[3] > body.uncertainty.band.B[0].high[3]);
});

test("the draws a request may ask for are the ones the sample holds", async () => {
  const over = await simulate(endpoint, "amount", { draws: 5 });
  assert.equal(over.status, 422);
  assert.match(over.body.detail, /carries 4 draws of its uncertainty, 5 were asked for/);
  // a panel whose recipe carries no uncertainty answers no band, whatever it was asked for
  const none = await simulate(endpoint, "conc", { draws: 2 });
  assert.equal(none.status, 200);
  assert.equal(none.body.uncertainty, undefined);
  // and a number which is no count at all is no request, while a null is a field which is absent
  assert.equal((await simulate(endpoint, "amount", { draws: null })).body.uncertainty, undefined);
  for (const draws of [-1, 1.5, "2"]) {
    const bad = await simulate(endpoint, "amount", { draws });
    assert.equal(bad.status, 422, `draws ${JSON.stringify(draws)}`);
  }
});

test("the spec hash of an answer carries the draws it was run with", async () => {
  const hash = async (body) => (await simulate(endpoint, "amount", body)).body.spec_hash;
  const none = await hash({});
  assert.notEqual(await hash({ draws: 2 }), none);
  assert.notEqual(await hash({ draws: 4 }), await hash({ draws: 2 }));
  assert.equal(await hash({ draws: 2 }), await hash({ draws: 2 }));
});

/**
 * Workers of which the first one hangs (it never answers), the others are workers of the pool;
 * `taken()` is called once the first one is given a job, after its deadline started.
 */
function firstWorkerHangs(taken = () => {}) {
  let count = 0;
  return (url) => {
    if (count++ > 0) return nodeWorker(url);
    const worker = new Worker("setInterval(() => {}, 1000);", { eval: true });
    const post = worker.postMessage.bind(worker);
    worker.postMessage = (message, transfer) => {
      post(message, transfer);
      // the messages of the setup of a worker carry no id, the one of a job does
      if (message?.id !== undefined) taken();
    };
    return worker;
  };
}

test("a simulation past the deadline of its request is a point which failed, and a queued one runs", async (t) => {
  // The deadlines follow a clock of the test, so a busy machine neither lets one pass while a
  // worker starts nor holds a simulation back past its own; the 300 ms of the hanging worker
  // pass at once, once it was given its job.
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let taken;
  const given = new Promise((resolve) => {
    taken = resolve;
  });
  const late = create({ workers: 1, createWorker: firstWorkerHangs(() => taken()) });
  const headers = { "content-type": "application/json", [DEADLINE_HEADER]: "300" };
  // the first simulation runs on the worker which hangs; the second one waits in the queue
  // for the deadline of the first, which counts from when a worker takes it, and then runs
  // under a deadline of its own
  const answers = Promise.all([
    simulate(late, "amount", { values: { dose: 0.01 } }, { headers }),
    simulate(late, "amount", { values: { dose: 0.02 } }, { headers }),
  ]);
  await given;
  t.mock.timers.tick(300);
  const [first, second] = await answers;
  assert.equal(first.status, 200);
  assert.deepEqual(first.body.status, { ok: false, points: 1, failed: [0] });
  assert.ok(first.body.curves.B[0].every((value) => value === null));
  assert.equal(second.status, 200);
  assert.deepEqual(second.body.status, { ok: true, points: 1, failed: [] });
  // a point past its deadline is kept in no cache: the state runs again
  const again = await simulate(late, "amount", { values: { dose: 0.01 } }, { headers });
  assert.deepEqual(again.body.status, { ok: true, points: 1, failed: [] });
});

test("the deadline of the endpoint is the one of a request without the header", async () => {
  const late = create({ workers: 1, createWorker: firstWorkerHangs(), deadlineMs: 200 });
  const { status, body } = await simulate(late, "amount", { values: { dose: 0.02 } });
  assert.equal(status, 200);
  assert.deepEqual(body.status, { ok: false, points: 1, failed: [0] });
  assert.throws(() => createPanelEndpoint({ bundle: pathToFileURL(bundleFile), deadlineMs: -1 }), /deadlineMs must be a whole number/);
  assert.throws(() => createPanelEndpoint({ bundle: pathToFileURL(bundleFile), deadlineMs: 1.5 }), /deadlineMs must be a whole number/);
});

test("a deadline of a request which is no whole number of milliseconds is refused", async () => {
  for (const text of ["-1", "1.5", "soon", "2147483648"]) {
    const headers = { "content-type": "application/json", [DEADLINE_HEADER]: text };
    const { status, body } = await simulate(endpoint, "amount", {}, { headers });
    assert.equal(status, 422, text);
    assert.match(body.detail, /X-Sbmlsim-Deadline-Ms/);
  }
});

test("the model keys of one compiled model share it in the pool", async () => {
  // as sbmlsim writes a variant, every model key of it names one compiled model: the pool
  // compiles it once and a worker instantiates it once, whichever key a run names
  const dir = tempDir("sbmlsim-core-panel-aliases-");
  cpSync(path.dirname(bundleFile), dir, { recursive: true });
  const data = JSON.parse(readFileSync(bundleFile, "utf8"));
  data.models.alias = { ...data.models[PANEL_MODEL] };
  for (const answers of Object.values(data.answers)) answers.panels.conc.run.model = "alias";
  const file = path.join(dir, "bundle.json");
  writeFileSync(file, JSON.stringify(data));
  const pool = await createPool({ ...runtimeBytes(), workers: 2, createWorker: nodeWorker });
  closing.push(pool);
  const added = [];
  const shared = create({
    bundle: pathToFileURL(file),
    pool: {
      maxQueuedJobs: pool.maxQueuedJobs,
      hasModel: (key) => pool.hasModel(key),
      addModel: (key, ...args) => {
        added.push(key);
        return pool.addModel(key, ...args);
      },
      simulate: (...args) => pool.simulate(...args),
    },
  });
  const [amount, conc] = await Promise.all([simulate(shared, "amount"), simulate(shared, "conc")]);
  assert.equal(added.length, 1);
  assert.deepEqual(bits(amount.body.curves.B[0]), bits(column(mainThread(), "B")));
  assert.deepEqual(bits(conc.body.curves["[A]"][0]), bits(column(mainThread(), "[A]", 1000)));
});
