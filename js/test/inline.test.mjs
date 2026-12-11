// The inline build (`inline.mjs`, built by `build.mjs` into the python package): the committed
// build is the one of the sources, it is one classic script, and its endpoint of a bundle held in
// memory, on workers started from the embedded source of the worker, answers the routes with the
// bits of the endpoint of the files.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import vm from "node:vm";
import { Worker } from "node:worker_threads";
import { after, before, test } from "node:test";

import { createPanelEndpoint } from "../panels.mjs";
import {
  PANEL_MODEL,
  ROOT,
  compilerWasm,
  drawsBundle,
  fileFetch,
  nodeWorker,
  panelBundle,
  runtimeBytes,
  runtimeUrls,
} from "./helpers.mjs";

const SCRIPT = path.join(ROOT, "python", "sbmlsim_core", "web", "sbmlsim-core.js");
const BASE = "local:toy";

let core;
let files;
let fromFiles;
let inline;

/** A simulation of a panel of an endpoint: its status and its body. */
async function simulate(fetcher, panel, body) {
  const response = await fetcher(`${BASE}/api/models/toy/panels/${panel}/simulate`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  return { status: response.status, body: await response.json() };
}

before(() => {
  // the script defines its global as a classic script does, in the context of this test
  vm.runInThisContext(readFileSync(SCRIPT, "utf8"), { filename: SCRIPT });
  core = globalThis.sbmlsimCore;
  const bundleFile = panelBundle();
  const dir = path.join(path.dirname(bundleFile), "models", PANEL_MODEL);
  files = {
    bundle: JSON.parse(readFileSync(bundleFile, "utf8")),
    models: {
      [`models/${PANEL_MODEL}/model.wasm`]: readFileSync(path.join(dir, "model.wasm")),
      [`models/${PANEL_MODEL}/model.json`]: readFileSync(path.join(dir, "model.json")),
    },
  };
  fromFiles = createPanelEndpoint({
    bundle: pathToFileURL(bundleFile),
    runtime: runtimeUrls(),
    workers: 2,
    createWorker: nodeWorker,
    fetch: fileFetch,
  });
  inline = core.createInlineEndpoint({
    bundle: files.bundle,
    files: files.models,
    ...runtimeBytes(),
    workers: 2,
    // the embedded worker as the classic script a browser starts from its blob: URL
    createWorker: () => new Worker(core.WORKER_SOURCE, { eval: true }),
  });
});

after(() => {
  fromFiles?.close();
  inline?.close();
});

test("the committed inline build is the one of the sources", () => {
  execFileSync(process.execPath, [path.join(ROOT, "js", "build.mjs"), "--check"], { stdio: "pipe" });
});

test("the inline build is one classic script of the version of the package", () => {
  const { version } = JSON.parse(readFileSync(path.join(ROOT, "js", "package.json"), "utf8"));
  assert.equal(core.CORE_VERSION, version);
  assert.equal(core.BUNDLE_CONTRACT, "panelbundle/7");
  const text = readFileSync(SCRIPT, "utf8");
  for (const syntax of ["import.meta", "\nexport ", "\nimport "]) assert.ok(!text.includes(syntax), syntax);
  assert.equal(typeof core.WORKER_SOURCE, "string");
  assert.ok(!core.WORKER_SOURCE.includes("import.meta"));
});

test("the inline build has the statistics (since 0.43.0)", async () => {
  const stats = core.createStats({ compiler: await core.createCompiler({ compiler: compilerWasm() }) });
  assert.equal(stats.sse([3, 4]), 25);
  assert.throws(() => stats.mse([]), { name: "StatsError", kind: "ValueError" });
  assert.equal(typeof core.StatsError, "function");
});

test("the inline build has the summaries of a sample (since 0.65.0)", () => {
  assert.deepEqual(core.boxStats([1, 2, 3, 4, 100]), {
    low_whisker: 1,
    q1: 2,
    median: 3,
    q3: 4,
    high_whisker: 4,
    outliers: [100],
  });
  assert.deepEqual(core.histogram([3], 1), { edges: [2.5, 3.5], counts: [1] });
});

test("the inline build exports the pool its PEtab fits simulate on", async () => {
  // `openPetab` takes a `pool` or a `runtime`, and a page which fits a PEtab problem across
  // workers needs the pool: without this export the only way to one is `createInlineEndpoint`,
  // which answers panel routes and hands its pool to nobody.
  assert.equal(typeof core.createPool, "function");
  const { engine, mathlib } = runtimeBytes();
  const pool = await core.createPool({
    engine,
    mathlib,
    workers: 1,
    createWorker: () => new Worker(core.WORKER_SOURCE, { eval: true }),
  });
  try {
    assert.equal(pool.size, 1);
    assert.equal(typeof pool.simulate, "function");
  } finally {
    await pool.close();
  }
});

test("the inline build has the sampling, the sensitivity analysis, the chaos expansion and the uncertainty (since 0.46.0)", async () => {
  const compiler = await core.createCompiler({ compiler: compilerWasm() });
  for (const name of ["createStats", "createSampling", "createSensitivity", "createChaos", "createUncertainty", "createCompiler"]) {
    assert.equal(typeof core[name], "function", name);
  }
  for (const name of ["StatsError", "SamplingError", "SensitivityError", "ChaosError", "UncertaintyError"]) {
    assert.equal(typeof core[name], "function", name);
  }
  const sampling = core.createSampling({ compiler });
  assert.equal(sampling.domainText(sampling.domain(0, 3, "integer")), "[0, 3] integer");
  const sensitivity = core.createSensitivity({ compiler });
  assert.deepEqual(sensitivity.classify([0.6, Number.NaN]), ["high", null]);
  assert.throws(() => sensitivity.sobolSequence(0, 4), { name: "SensitivityError", kind: "ValueError" });
  const chaos = core.createChaos({ compiler });
  assert.deepEqual(chaos.expansion(2, 1), [[0, 0], [1, 0], [0, 1]]);
  assert.throws(() => chaos.expansion(0, 1), { name: "ChaosError", kind: "ValueError" });
  const uncertainty = core.createUncertainty({ compiler });
  assert.deepEqual(uncertainty.uncertainMoments({ type: "Fixed", value: 3 }), [3, 0]);
  assert.throws(() => new uncertainty.Propagation({ scenarios: [], variables: [] }), {
    name: "UncertaintyError",
    kind: "ValueError",
  });
});

test("the inline endpoint answers the routes of the bundle held in memory", async () => {
  for (const panel of ["amount", "conc"]) {
    const response = await inline(`${BASE}/api/models/toy/panels/${panel}`);
    assert.equal(response.status, 200);
    assert.equal((await response.json()).panel.id, panel);
  }
});

test("a simulation of the inline endpoint has the bits of the endpoint of the files", async () => {
  for (const body of [{}, { values: { dose: 0.02 }, grid: { speed: 3 } }]) {
    for (const panel of ["amount", "conc"]) {
      const expected = await simulate(fromFiles, panel, body);
      const answered = await simulate(inline, panel, body);
      assert.equal(answered.status, 200);
      assert.deepEqual(answered.body.curves, expected.body.curves);
      assert.deepEqual(answered.body.x, expected.body.x);
      assert.equal(answered.body.provenance.spec_hash, expected.body.provenance.spec_hash);
    }
  }
});

test("a file the bundle does not have is a 404 of the inline endpoint, and nothing is fetched", async () => {
  const fetched = [];
  const original = globalThis.fetch;
  globalThis.fetch = (url) => {
    fetched.push(String(url));
    return original(url);
  };
  try {
    const endpoint = core.createInlineEndpoint({
      bundle: { ...files.bundle },
      files: {},
      ...runtimeBytes(),
      workers: 1,
      createWorker: () => new Worker(core.WORKER_SOURCE, { eval: true }),
    });
    const { status } = await simulate(endpoint, "amount", {});
    endpoint.close();
    assert.equal(status, 500);
  } finally {
    globalThis.fetch = original;
  }
  assert.deepEqual(fetched, []);
});

test("the bundle as its JSON text keeps a seed past 2^53, which an object of JSON.parse rounds (since 0.81.0)", async () => {
  // the panel of the largest seed of the draws toy of sbmlsim, whose grid draws what the service
  // draws by its bits, from the bundle held in memory as its text
  const bundleFile = drawsBundle();
  const text = readFileSync(bundleFile, "utf8");
  const content = JSON.parse(text);
  const models = {};
  for (const entry of Object.values(content.models)) {
    for (const name of ["model.wasm", "model.json"]) {
      models[`${entry.compiled}/${name}`] = readFileSync(path.join(path.dirname(bundleFile), entry.compiled, name));
    }
  }
  const served = JSON.parse(readFileSync(path.join(path.dirname(bundleFile), "service-answers.json"), "utf8"))[
    'panels/decay_big/simulate {"grid":{"x0":3}}'
  ];
  const endpoint = core.createInlineEndpoint({
    bundle: text,
    files: models,
    ...runtimeBytes(),
    workers: 1,
    createWorker: () => new Worker(core.WORKER_SOURCE, { eval: true }),
  });
  try {
    const response = await endpoint("local:draws/api/models/draws/panels/decay_big/simulate", {
      method: "POST",
      body: JSON.stringify(served.request),
    });
    assert.equal(response.status, 200);
    const body = await response.json();
    const doubles = (values) => Array.from(new BigUint64Array(Float64Array.from(values).buffer));
    served.curves.x.forEach((row, g) => assert.deepEqual(doubles(body.curves.x[g]), doubles(row), `point ${g}`));
  } finally {
    endpoint.close();
  }
  // an object of JSON.parse holds the double nearest a seed past 2^53, which is another seed: the
  // largest seed rounds to 2^64 and the child seed 12044954469832556778 of a point of a scan to a
  // seed below 2^64, either refused instead of drawn from
  assert.throws(
    () => core.createInlineEndpoint({ bundle: content, files: models, ...runtimeBytes(), workers: 1 }),
    /the seed 18446744073709552000, which is no integer below 2\^53 .* as its JSON text/,
  );
  const scan = JSON.parse(text.replaceAll("18446744073709551615", "7"));
  assert.equal(scan.answers[scan.variant].figures.scan.runs["task_scan[1]"].seed, 12044954469832557000);
  assert.throws(
    () => core.createInlineEndpoint({ bundle: scan, files: models, ...runtimeBytes(), workers: 1 }),
    /the seed (12044954469832557000|16081263674058681000), which is no integer below 2\^53/,
  );
  // a seed below 2^53 of an object is the seed itself
  const small = JSON.parse(
    text
      .replaceAll("18446744073709551615", "7")
      .replaceAll("12044954469832556778", "1")
      .replaceAll("16081263674058681095", "2"),
  );
  const rounded = core.createInlineEndpoint({
    bundle: small,
    files: models,
    ...runtimeBytes(),
    workers: 1,
    createWorker: () => new Worker(core.WORKER_SOURCE, { eval: true }),
  });
  try {
    const response = await rounded("local:draws/api/models/draws/panels/decay_big/simulate", {
      method: "POST",
      body: JSON.stringify(served.request),
    });
    assert.equal(response.status, 200);
  } finally {
    rounded.close();
  }
});
