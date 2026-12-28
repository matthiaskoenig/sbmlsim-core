// The starts of a fit drawn from the priors and the store of results (`results.mjs`, the
// contract `results/1`).
//
// The draws of a page are the ones of python and of the command line to the bit, since all of
// them draw in `compiler.wasm` or in its crate: the starts of the store python wrote
// (`testdata/results/python.json`) and of a store of the command line are the starts a page
// draws. The store a page writes is `testdata/results/javascript.json`, which python and Rust
// read; `RESULTS_BLESS=1 node --test test/results.test.mjs` writes it anew.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { START_SAMPLINGS, openPetab } from "../petab.mjs";
import { RESULTS_CONTRACT, ResultsError, loadResults, saveResults } from "../results.mjs";
import { ROOT, cli, compilerWasm, loaderRuntime, tempDir } from "./helpers.mjs";

const DATA = path.join(ROOT, "testdata", "results");
const PROBLEM = path.join(DATA, "problem");
const DEMO = path.join(ROOT, "docs", "demo", "conversion");

/** The doubles of the opaque entry of the fixtures, every kind of double JSON has no text for. */
const SPECIALS = Float64Array.of(NaN, Infinity, -Infinity, -0, 5e-324, 1.7976931348623157e308, 0.1);

/** The files of a problem in a directory, by their names. */
function filesOf(directory) {
  const files = {};
  for (const name of readdirSync(directory)) {
    if (/\.(ya?ml|tsv|xml)$/i.test(name)) files[name] = readFileSync(path.join(directory, name), "utf8");
  }
  return files;
}

let compilerPromise = null;
async function open(directory = PROBLEM) {
  compilerPromise ??= createCompiler({ compiler: compilerWasm() });
  return openPetab({ compiler: await compilerPromise, runtime: await loaderRuntime(), files: filesOf(directory) });
}

/** The bits of doubles, so that a NaN, its payload and -0 compare. */
function bits(values) {
  return Array.from(new BigUint64Array(Float64Array.from(values).buffer), String);
}

/** Asserts that two answers are equal to the bit, their typed arrays by their bytes. */
function same(a, b, at = "") {
  if (a instanceof Float64Array) {
    assert.ok(b instanceof Float64Array, at);
    assert.deepEqual(bits(a), bits(b), at);
  } else if (typeof a === "number") {
    assert.equal(typeof b, "number", at);
    assert.deepEqual(bits([a]), bits([b]), at);
  } else if (Array.isArray(a)) {
    assert.ok(Array.isArray(b) && a.length === b.length, at);
    a.forEach((item, k) => same(item, b[k], `${at}[${k}]`));
  } else if (a !== null && typeof a === "object") {
    assert.deepEqual(Object.keys(b).sort(), Object.keys(a).sort(), at);
    for (const key of Object.keys(a)) same(a[key], b[key], `${at}.${key}`);
  } else {
    assert.equal(b, a, at);
  }
}

test("a page draws the starts of python and of the command line from the priors", async () => {
  const problem = await open();
  try {
    assert.deepEqual(START_SAMPLINGS, ["uniform", "prior"]);
    const draws = problem.drawStarts(5, { seed: 11, sampling: "prior" });
    assert.equal(draws.length, 5);
    assert.deepEqual(problem.drawStarts(2, { seed: 11n, sampling: "prior" }), draws.slice(0, 2));
    for (const start of draws) for (const value of start) assert.ok(value >= 0.01 && value <= 10);
    assert.throws(() => problem.drawStarts(2, { sampling: "normal" }), /one of uniform, prior/);
    assert.throws(() => problem.drawStarts(2, { seeds: 1 }), /unknown options seeds/);
    // the starts of the fit python wrote
    const python = loadResults(readFileSync(path.join(DATA, "python.json"), "utf8"));
    const fit = python.entries.find(({ kind }) => kind === "fit").value;
    assert.deepEqual(
      fit.runs.map(({ start }) => Array.from(start)),
      problem.starts(3, 1, "prior").map((start) => Array.from(start)),
    );
    // the starts of a fit of the command line, and its store, which a page reads
    const scratch = tempDir("sbmlsim-core-results-");
    try {
      const store = path.join(scratch, "store.json");
      execFileSync(
        cli(),
        ["petab", path.join(PROBLEM, "problem.yaml"), "--fit", "--starts", "4", "--seed", "9", "--sampling", "prior", "--results", store, "-t", "2"],
        { stdio: ["ignore", "ignore", "pipe"] },
      );
      const native = loadResults(readFileSync(store, "utf8"), { problem });
      assert.deepEqual(native.problem, problem.identity);
      assert.deepEqual(native.warnings, []);
      const runs = native.entries[0].value.runs;
      assert.deepEqual(
        runs.map(({ start }) => Array.from(start)),
        problem.starts(4, 9n, "prior").map((start) => Array.from(start)),
      );
      // a fit of the page from the same starts reaches the same optima, to the rounding of
      // the native engine
      const page = await problem.fit({ starts: 4, seed: 9, sampling: "prior" });
      for (const [k, run] of page.runs.entries()) {
        assert.deepEqual(Array.from(run.start), Array.from(runs[k].start));
        for (const [j, value] of run.x.entries()) {
          assert.ok(Math.abs(value - runs[k].x[j]) <= 1e-6 * Math.abs(value), `${run.x} ${runs[k].x}`);
        }
      }
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  } finally {
    problem.close();
  }
});

/** The answers of the fixtures: a fit, a profile, a sampling and an opaque value. */
async function answers(problem) {
  const fit = await problem.fit({ starts: 3, seed: 1, sampling: "prior" });
  const profile = await problem.profile(fit.x, { maxPoints: 6 });
  const sample = await problem.sample(fit.x, { samples: 30, seed: 2 });
  const members = fit.runs.map((run) => run.x);
  const ensemble = await problem.predictEnsemble(members, { quantiles: [0.1], noise: true, points: 12 });
  const opaque = {
    specials: SPECIALS,
    matrix: [Float64Array.of(0, 1), Float64Array.of(2, 3), Float64Array.of(4, 5)],
    label: "a value of no analysis",
    count: 3,
    nan: NaN,
  };
  return { fit, profile, sample, ensemble, opaque };
}

/** Checks a store of the fixtures against what the page computes itself. */
async function checkFixture(store, problem) {
  const value = (kind) => store.entries.find((entry) => entry.kind === kind).value;
  const fit = value("fit");
  const mine = problem.starts(3, 1, "prior");
  assert.deepEqual(
    fit.runs.map(({ start }) => Array.from(start)),
    mine.map((start) => Array.from(start)),
  );
  assert.ok(fit.x instanceof Float64Array && fit.runs.every((run) => run.trace instanceof Float64Array));
  assert.deepEqual(
    value("profile").profiles.map(({ parameter }) => parameter),
    ["k1", "k2"],
  );
  const sample = value("sample");
  assert.equal(sample.chains.length, 1);
  assert.equal(sample.chains[0].x.length, 31);
  assert.ok(sample.chains[0].logPosterior instanceof Float64Array);
  const ensemble = value("ensemble");
  assert.equal(ensemble.members, 3);
  assert.deepEqual(ensemble.failures, []);
  const curve = ensemble.curves[0];
  assert.ok(curve.time instanceof Float64Array && curve.time.length >= 12);
  assert.equal(curve.prediction.quantiles.length, 1);
  assert.equal(curve.prediction.quantiles[0].length, curve.time.length);
  assert.equal(curve.observation.bands[1].level, 0.95);
  const opaque = value("opaque");
  assert.deepEqual(bits(opaque.specials), bits(SPECIALS));
  assert.deepEqual(opaque.matrix.map((row) => Array.from(row)), [[0, 1], [2, 3], [4, 5]]);
  assert.equal(opaque.label, "a value of no analysis");
  assert.equal(opaque.count, 3);
  assert.ok(Number.isNaN(opaque.nan));
  // written and read again, it reads the same
  const again = loadResults(saveResults(store));
  for (const [k, entry] of store.entries.entries()) same(again.entries[k].value, entry.value, entry.kind);
}

test("a store reads back every answer of a page to the bit", async () => {
  const problem = await open();
  try {
    const written = await answers(problem);
    const entries = Object.entries(written).map(([kind, value]) => ({ kind, name: `the ${kind}`, value }));
    const text = saveResults({ problem, entries });
    const read = loadResults(text, { problem });
    assert.equal(read.contract, RESULTS_CONTRACT);
    assert.deepEqual(read.problem, problem.identity);
    for (const [k, { kind, name, value }] of entries.entries()) {
      assert.equal(read.entries[k].kind, kind);
      assert.equal(read.entries[k].name, name);
      same(read.entries[k].value, value, kind);
    }
    // written again, it is the same text
    assert.equal(saveResults(read), text);
    // the arrays are base64 of their doubles
    const document = JSON.parse(text);
    const sample = document.entries.find(({ kind }) => kind === "sample").value;
    assert.deepEqual(sample.values.shape, [1, 31, 2]);
    assert.equal(typeof sample.values.f64, "string");
    if (process.env.RESULTS_BLESS) {
      const fixture = saveResults({ problem, entries: entries.map(({ kind, value }) => ({ kind, value })) });
      writeFileSync(path.join(DATA, "javascript.json"), fixture);
    }
  } finally {
    problem.close();
  }
});

test("a store keeps what the No-U-Turn sampler reports of its chains", async () => {
  const problem = await open();
  try {
    const fit = await problem.fit({ starts: 1, seed: 1 });
    const sample = await problem.sample(fit.x, { method: "nuts", samples: 20, seed: 2, nuts: { chains: 2, tune: 30 } });
    assert.equal(sample.nuts.tuned, 30);
    const text = saveResults({ problem, entries: [{ kind: "sample", value: sample }] });
    const read = loadResults(text, { problem });
    same(read.entries[0].value, sample, "sample");
    assert.ok(read.entries[0].value.nuts.stepSize instanceof Float64Array);
    assert.equal(read.entries[0].value.settings.nuts.massMatrix, "dense");
    assert.equal(saveResults(read), text);
  } finally {
    problem.close();
  }
});

test("a page reads the store of python and its own fixture", async () => {
  const problem = await open();
  try {
    for (const name of ["python.json", "javascript.json"]) {
      const store = loadResults(readFileSync(path.join(DATA, name), "utf8"), { problem });
      await checkFixture(store, problem);
    }
    const page = loadResults(readFileSync(path.join(DATA, "javascript.json"), "utf8"));
    const fit = page.entries.find(({ kind }) => kind === "fit").value;
    assert.ok(fit.runs.every((run) => run.simulations > 0 && Number.isFinite(run.offset)));
  } finally {
    problem.close();
  }
});

test("a store of another problem is refused and of another engine warns", async () => {
  const problem = await open();
  const demo = await open(DEMO);
  try {
    const text = saveResults({ problem, entries: [{ kind: "fit", value: await problem.fit() }] });
    assert.throws(() => loadResults(text, { problem: demo }), (error) => {
      assert.ok(error instanceof ResultsError);
      assert.match(error.message, /not of this one/);
      return true;
    });
    assert.equal(loadResults(text, { problem: demo, check: false }).entries.length, 1);
    const document = JSON.parse(text);
    document.problem.engine = "0.1.0";
    const older = loadResults(JSON.stringify(document), { problem });
    assert.deepEqual(older.warnings, [`the results are of the engine 0.1.0, this one is ${problem.identity.engine}`]);
    document.problem.parameters = ["k2", "k1"];
    assert.throws(() => loadResults(JSON.stringify(document), { problem }), /estimates the parameters/);
    for (const [bad, message] of [
      ["[]", /no object/],
      ["{}", /no contract/],
      ['{"contract": "results/2"}', /is not results\/1/],
      ["nope", /no JSON/],
    ]) {
      assert.throws(() => loadResults(bad), message);
    }
    const broken = JSON.parse(text);
    broken.entries[0].value.runs[0].x = { f64: "AAAA" };
    assert.throws(() => loadResults(JSON.stringify(broken)), /no whole doubles/);
    assert.throws(() => saveResults({ problem: {}, entries: [] }), /identity/);
  } finally {
    problem.close();
    demo.close();
  }
});
