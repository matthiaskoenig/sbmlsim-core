// The selection of a model of a PEtab v2 problem in the JavaScript host (`select` of
// `petab.mjs`): the search of `sbmlsim-petab` in `compiler.wasm`, driven ask/tell, the fits of
// the candidates of a step simulated by the loader or the pool.
//
// The decisive check is that a page selects the model of the command line with its fits
// (`sbmlsim-core petab --select request.json --browser`, the same ask/tell of `sbmlsim-petab`
// natively, its simulations on `engine.wasm` in wasmtime), to the tolerances of
// `assertSameSelection`, and that a pool gives the bits of the loader. The problem is the one of the test
// cases of petab-select in PEtab v2 (`testdata/petab_select`), whose selected models the
// selections recover. The comparison needs a command line built with the features `native`
// and `browser`, which CI builds.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { SELECT_METHODS, openPetab } from "../petab.mjs";
import { RESULT_KINDS, loadResults, saveResults } from "../results.mjs";
import { createPool } from "../pool.mjs";
import { ROOT, cli, compilerWasm, loaderRuntime, nodeWorker, tempDir } from "./helpers.mjs";

/** The problem of the test cases of petab-select. */
const SELECT = path.join(ROOT, "testdata", "petab_select");

/** The files of a problem in a directory, by their names. */
function filesOf(directory) {
  const files = {};
  for (const name of readdirSync(directory)) {
    if (/\.(ya?ml|tsv|xml|sbml)$/i.test(name)) files[name] = readFileSync(path.join(directory, name), "utf8");
  }
  return files;
}

let compilerPromise = null;
function compiler() {
  compilerPromise ??= createCompiler({ compiler: compilerWasm() });
  return compilerPromise;
}

/** The table of a model space of the test cases. */
function space(name) {
  return readFileSync(path.join(SELECT, name), "utf8");
}

/**
 * The answer of the command line to a request of `select/1` on `engine.wasm`, and the text of
 * the store of results it writes.
 */
function cliSelectAndStore(yaml, request) {
  const scratch = tempDir("sbmlsim-core-select-");
  try {
    const input = path.join(scratch, "request.json");
    const output = path.join(scratch, "answer.json");
    const store = path.join(scratch, "results.json");
    writeFileSync(input, JSON.stringify(request));
    execFileSync(
      cli(),
      ["petab", path.join(SELECT, yaml), "--select", input, "--browser", "-o", output, "--results", store],
      { stdio: ["ignore", "ignore", "pipe"] },
    );
    return { answer: JSON.parse(readFileSync(output, "utf8")), store: readFileSync(store, "utf8") };
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

/** The answer of the command line to a request of `select/1` on `engine.wasm`. */
function cliSelect(yaml, request) {
  return cliSelectAndStore(yaml, request).answer;
}

/** The difference of two numbers relative to `scale`; 0 for the same number which is not finite. */
function apart(a, b, scale = Math.max(Math.abs(b), 1)) {
  if (!Number.isFinite(a) || !Number.isFinite(b)) return Object.is(a, b) ? 0 : Infinity;
  return Math.abs(a - b) / scale;
}

/**
 * Asserts that the selection of a page is the one of the command line: the same steps and
 * candidates in the same order, the same model selected and the same ranking; the objectives
 * and the criteria to `1e-4` (in the units of the log-likelihood, far below a difference of the
 * criteria which decides a step), the optima to `1e-2` relative and the Akaike weights to `1e-4`.
 *
 * Both run the search and the fits of `sbmlsim-petab` ask/tell on the simulations of
 * `engine.wasm`, but the command line runs that Rust natively and the page in `compiler.wasm`,
 * where a logarithm or a power of the fit (the scales of the parameters, the rows of an
 * estimated noise) is the one of the libm of Rust and not the one of the platform, and may
 * differ in its last bit. An optimizer carries such a difference on, and on a flat optimum (the
 * model `M1_7` estimates the three rates and the noise of six measurements) it stops at its
 * tolerance at another point of the valley, its objective up to `2e-5` apart.
 * `crates/petab/tests/select.rs` checks that the ask/tell selects with the fits of the batch to
 * the bit where the math library is the same. The record counts the candidates which were the
 * same to the bit and the largest differences.
 */
function assertSameSelection(page, native, label, record) {
  assert.equal(page.selected, native.selected, label);
  assert.equal(page.stop, native.stop.replace(/_([a-z])/g, (_, c) => c.toUpperCase()), label);
  assert.deepEqual(page.steps, native.steps, label);
  assert.equal(page.candidates.length, native.candidates.length, label);
  for (const [k, candidate] of page.candidates.entries()) {
    const expected = native.candidates[k];
    const at = `${label}: ${candidate.id}`;
    assert.equal(candidate.id, expected.id, at);
    assert.deepEqual(candidate.estimated, expected.estimated, at);
    const objective = Math.max(
      apart(candidate.objective, expected.objective, 1),
      ...["AIC", "AICc", "BIC"].map((name) => apart(candidate.criteria[name], expected.criteria[name], 2)),
    );
    const x = Math.max(0, ...candidate.x.map((value, j) => apart(value, expected.x[j])));
    record.objective = Math.max(record.objective ?? 0, objective);
    record.x = Math.max(record.x ?? 0, x);
    assert.ok(objective < 1e-4, `${at}: ${candidate.objective} != ${expected.objective}`);
    assert.ok(x < 1e-2, `${at}: ${candidate.x} != ${expected.x}`);
    const same = candidate.objective === expected.objective && candidate.x.every((value, j) => value === expected.x[j]);
    record.exact = (record.exact ?? 0) + (same ? 1 : 0);
    record.candidates = (record.candidates ?? 0) + 1;
  }
  assert.deepEqual(
    page.ranking.map(({ id }) => id),
    native.ranking.map(({ id }) => id),
    label,
  );
  for (const [k, row] of page.ranking.entries()) {
    const weight = Math.abs(row.weight - native.ranking[k].weight);
    record.weight = Math.max(record.weight ?? 0, weight);
    assert.ok(weight < 1e-4, `${label}: the weight of ${row.id}`);
  }
}

test("a page selects the model of the command line with its fits", async (t) => {
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtime.modules, workers: 3, createWorker: nodeWorker });
  const files = filesOf(SELECT);
  const here = await openPetab({ compiler: await compiler(), runtime, files, yaml: "problem.yaml" });
  const there = await openPetab({ compiler: await compiler(), pool, files, yaml: "problem.yaml" });
  const record = {};
  try {
    for (const [method, criterion] of [
      ["forward", "AIC"],
      ["backward", "AICc"],
    ]) {
      const native = cliSelect("problem.yaml", {
        contract: "select/1",
        space: space("model_space.tsv"),
        method,
        criterion,
        fit: { starts: 3, seed: 5 },
      });
      const options = { space: space("model_space.tsv"), method, criterion, starts: 3, seed: 5 };
      const loader = await here.select(options);
      assertSameSelection(loader, native, `${method} on the loader`, record);
      // the workers of a pool run the simulations of the loader, so a pool gives its bits
      const workers = await there.select(options);
      assert.deepEqual(workers.candidates, loader.candidates, `${method} on a pool`);
      assert.deepEqual(workers.ranking, loader.ranking, `${method} on a pool`);
      assert.equal(workers.selected, loader.selected, `${method} on a pool`);
      // the model of petab-select's test cases 0002 and 0004
      assert.equal(loader.selected, "M1_3-000");
      assert.equal(loader.method, method);
      assert.equal(loader.fit.starts, 3);
      assert.equal(loader.fit.optimizer.algorithm, "trustRegion");
    }
    t.diagnostic(
      `${record.exact} of ${record.candidates} candidates the same to the bit; the largest difference ` +
        `of an objective or half a criterion ${record.objective}, relative of an optimum ${record.x}, ` +
        `of a weight ${record.weight}`,
    );
  } finally {
    here.close();
    there.close();
    pool.close();
  }
});

test("a brute force selection on a pool ranks every model of the space", async () => {
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtime.modules, workers: 4, createWorker: nodeWorker });
  const problem = await openPetab({ compiler: await compiler(), pool, files: filesOf(SELECT), yaml: "problem.yaml" });
  try {
    const progress = [];
    const answer = await problem.select({
      space: [{ id: "M1", parameters: { k1: [0, 0.2, "estimate"], k2: [0, 0.1, "estimate"], k3: [0, "estimate"] } }],
      method: "bruteForce",
      criterion: "BIC",
      starts: 2,
      maxIterations: 200,
      onProgress: (step) => progress.push(step),
    });
    // the model of petab-select's test case 0003
    assert.equal(answer.selected, "M1-110");
    assert.equal(answer.stop, "exhausted");
    assert.equal(answer.candidates.length, 18);
    assert.equal(answer.ranking.length, 18);
    assert.equal(answer.ranking[0].id, "M1-110");
    assert.equal(answer.ranking[0].delta, 0);
    const total = answer.ranking.reduce((sum, row) => sum + row.weight, 0);
    assert.ok(Math.abs(total - 1) < 1e-12);
    const best = answer.candidates.find(({ id }) => id === "M1-110");
    assert.deepEqual(best.parameters, { k1: 0.2, k2: 0.1, k3: 0 });
    assert.deepEqual(best.estimated, ["sigma_x2"]);
    assert.ok(Math.abs(best.criteria.BIC - -6.383646034817486) < 1e-6);
    assert.ok(best.x instanceof Float64Array);
    assert.equal(answer.fit.optimizer.maxIterations, 200);
    assert.ok(progress.length > 1);
    assert.equal(progress[0].step, 1);
    assert.equal(progress[0].candidates.length, 18);
    assert.ok(progress.at(-1).simulations > progress[0].simulations);
  } finally {
    problem.close();
    pool.close();
  }
});

test("a selection refuses what it does not know and stops at an aborted signal", async () => {
  const problem = await openPetab({
    compiler: await compiler(),
    runtime: await loaderRuntime(),
    files: filesOf(SELECT),
    yaml: "problem.yaml",
  });
  try {
    const tsv = space("model_space.tsv");
    assert.deepEqual(SELECT_METHODS, ["forward", "backward", "bruteForce"]);
    await assert.rejects(problem.select({}), /space is the model space/);
    await assert.rejects(problem.select({ space: tsv, method: "famos" }), /method is one of/);
    await assert.rejects(problem.select({ space: tsv, criterion: "DIC" }), /criterion is one of/);
    await assert.rejects(problem.select({ space: tsv, walkers: 4 }), /unknown options walkers/);
    await assert.rejects(problem.select({ space: tsv, maxModels: 4 }), /max_models/);
    await assert.rejects(problem.select({ space: tsv, sampling: "sobol" }), /sampling is one of/);
    await assert.rejects(problem.select({ space: "model_subspace_id\tk9\nM\t0;estimate\n" }), /k9/);
    await assert.rejects(problem.select({ space: tsv, signal: AbortSignal.abort() }));
    const controller = new AbortController();
    await assert.rejects(
      problem.select({ space: tsv, onProgress: () => controller.abort(), signal: controller.signal }),
      { name: "AbortError" },
    );
  } finally {
    problem.close();
  }
});

test("a selection reads back from a store of results, the one of the command line as well", async () => {
  const problem = await openPetab({
    compiler: await compiler(),
    runtime: await loaderRuntime(),
    files: filesOf(SELECT),
    yaml: "problem.yaml",
  });
  try {
    const answer = await problem.select({ space: space("model_space.tsv"), method: "backward", starts: 2, seed: 4 });
    assert.equal(answer.fit.sampling, "uniform");
    const text = saveResults({ problem, entries: [{ kind: "select", value: answer }] });
    const again = loadResults(text, { problem }).entries[0].value;
    assert.deepEqual(again, answer);
    assert.ok(RESULT_KINDS.includes("select"));

    // the store of `petab --select --results`, written by Rust, reads as the answer of a page
    const request = {
      contract: "select/1",
      space: space("model_space.tsv"),
      method: "backward",
      fit: { starts: 2, seed: 4, sampling: "prior" },
    };
    const cli = cliSelectAndStore("problem.yaml", request);
    const stored = loadResults(cli.store, { problem }).entries.find(({ kind }) => kind === "select").value;
    assert.equal(stored.selected, cli.answer.selected);
    assert.equal(stored.fit.sampling, "prior");
    assert.equal(stored.candidates.length, cli.answer.candidates.length);
    for (const [k, candidate] of stored.candidates.entries()) {
      const expected = cli.answer.candidates[k];
      assert.equal(candidate.id, expected.id);
      assert.equal(candidate.objective, expected.objective);
      assert.deepEqual(candidate.x, Float64Array.from(expected.x));
    }
    // and written again by a page, it is the same store
    const rewritten = saveResults({ problem, entries: [{ kind: "select", value: stored }] });
    assert.deepEqual(loadResults(rewritten, { problem }).entries[0].value, stored);
  } finally {
    problem.close();
  }
});
