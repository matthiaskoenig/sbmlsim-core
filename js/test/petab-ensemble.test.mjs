// The prediction bands of an ensemble of a PEtab v2 problem in the JavaScript host
// (`predictEnsemble` of `petab.mjs`): the prediction of the members asked for in batches by
// `compiler.wasm`, simulated by the loader or the pool, and summarized by the Rust of
// `sbmlsim-petab`.
//
// The decisive check is that a page gives the bands of the command line to the bit
// (`sbmlsim-core petab --ensemble request.json --browser`, the same ask/tell of
// `sbmlsim-petab` natively, its simulations on `engine.wasm` in wasmtime): the summary is the
// same Rust in both, every transcendental of libm. The native engine of
// `Executor::predict_ensemble` is another build of the integrator, whose steps may differ from
// those of `engine.wasm`. The lower observation bands amplify small differences in
// simulated state. Integrate both at 1e-10 relative tolerance and compare native
// bands within 1e-6. The problems are the
// conversion problem of the live demo of the documentation and the benchmark problem of Boehm
// et al. 2014 (`testdata/petab`). The comparison needs a command line built with
// the features `native` and `browser`, which CI builds.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { ensembleFromProfiles, ensembleFromRuns, ensembleFromSample, openPetab } from "../petab.mjs";
import { createFitPlots, loadPlot } from "../plot.mjs";
import { createPool } from "../pool.mjs";
import { ROOT, cli, compilerWasm, loaderRuntime, nodeWorker, runtimeDir, tempDir } from "./helpers.mjs";

/** The conversion problem of the live demo of the documentation. */
const DEMO = path.join(ROOT, "docs", "demo", "conversion");

/** The benchmark problem of Boehm et al. 2014. */
const BOEHM = path.join(ROOT, "testdata", "petab", "Boehm_JProteomeRes2014");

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

const integration = { relativeTolerance: 1e-10, absoluteTolerance: 1e-13 };

/** The answer of the command line to a request of an ensemble, on `engine.wasm` with `browser`. */
function cliEnsemble(directory, request, browser) {
  const scratch = tempDir("sbmlsim-core-ensemble-");
  try {
    const input = path.join(scratch, "request.json");
    const output = path.join(scratch, "answer.json");
    writeFileSync(input, JSON.stringify(request));
    const args = ["petab", path.join(directory, "problem.yaml"), "--ensemble", input, "-o", output];
    args.push("--relative-tolerance", String(integration.relativeTolerance), "--absolute-tolerance", String(integration.absoluteTolerance));
    if (browser) args.push("--browser");
    execFileSync(cli(), args, { stdio: ["ignore", "ignore", "pipe"] });
    return JSON.parse(readFileSync(output, "utf8"));
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

/** The values of the JSON of the command line: a number, `null` for one which is not finite. */
function json(values) {
  return Array.from(values, (value) => (Number.isFinite(value) ? value : null));
}

/** The summaries of a page and of the command line, each value within `tolerance` (0: the same bits). */
function assertSameSummary(page, native, tolerance, label) {
  const same = (a, b, what) => {
    const got = json(a);
    assert.equal(got.length, b.length, `${label}: ${what}`);
    for (const [k, value] of got.entries()) {
      const expected = b[k];
      if (tolerance === 0 || value === null || expected === null) {
        assert.equal(value, expected, `${label}: ${what} ${k}`);
      } else {
        const scale = Math.max(Math.abs(value), Math.abs(expected), 1e-300);
        assert.ok(Math.abs(value - expected) <= tolerance * scale, `${label}: ${what} ${k}: ${value} ${expected}`);
      }
    }
  };
  for (const key of ["median", "mean", "std"]) same(page[key], native[key], key);
  assert.equal(page.bands.length, native.bands.length);
  for (const [k, band] of page.bands.entries()) {
    assert.equal(band.level, native.bands[k].level);
    same(band.lower, native.bands[k].lower, `lower ${band.level}`);
    same(band.upper, native.bands[k].upper, `upper ${band.level}`);
  }
  for (const [k, row] of page.quantiles.entries()) same(row, native.quantiles[k], `quantile ${k}`);
}

/** Asserts that the bands of a page are the ones of the command line. */
function assertSameBands(page, native, tolerance, label) {
  assert.deepEqual(page.parameters, native.parameters, label);
  assert.equal(page.members, native.members, label);
  assert.deepEqual(
    page.failures.map(({ member, message }) => [member, message]),
    native.failures,
    label,
  );
  assert.equal(page.curves.length, native.curves.length, label);
  for (const [k, curve] of page.curves.entries()) {
    const expected = native.curves[k];
    assert.equal(curve.observable, expected.observable, label);
    assert.equal(curve.experiment, expected.experiment, label);
    assert.deepEqual(curve.time, Float64Array.from(expected.time), label);
    assertSameSummary(curve.prediction, expected.prediction, tolerance, `${label}: ${curve.observable}`);
    if (expected.observation === null) {
      assert.equal(curve.observation, null, label);
    } else {
      assertSameSummary(curve.observation, expected.observation, tolerance, `${label}: ${curve.observable} observed`);
    }
  }
}

/** `n` members around a point, every value scaled by a factor between 0.7 and 1.3. */
function membersAround(x, n) {
  return Array.from({ length: n }, (_, k) => Array.from(x, (value, j) => value * (0.7 + (0.6 * ((k * 7 + j * 13 + 3) % 17)) / 16)));
}

test("a page predicts the bands of the command line to the bit", async (t) => {
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtime.modules, workers: 3, createWorker: nodeWorker });
  t.after(() => pool.close());
  for (const directory of [DEMO, BOEHM]) {
    const files = filesOf(directory);
    const here = await openPetab({ compiler: await compiler(), runtime, files, options: integration });
    const there = await openPetab({ compiler: await compiler(), pool, files, options: integration });
    try {
      const members = membersAround(here.nominal, 23);
      const weights = members.map((_, k) => 1 + (k % 4));
      const settings = { points: 40, levels: [0.5, 0.9], quantiles: [0, 0.2], noise: true, batch: 10, weights };
      const browser = cliEnsemble(directory, { members, settings }, true);
      const native = cliEnsemble(directory, { members, settings }, false);
      const progress = [];
      const options = { ...settings, onProgress: (step) => progress.push(step) };
      const loader = await here.predictEnsemble(members, options);
      const name = path.basename(directory);
      assertSameBands(loader, browser, 0, `${name} on the loader`);
      const workers = await there.predictEnsemble(members, settings);
      assertSameBands(workers, browser, 0, `${name} on a pool`);
      // the native engine differs from engine.wasm within the tolerances of the integrator
      assertSameBands(loader, native, 1e-6, `${name} natively`);
      assert.equal(loader.weighted, true);
      assert.deepEqual(loader.levels, Float64Array.from([0.5, 0.9]));
      assert.equal(progress.at(-1).done, 23);
      assert.equal(progress.at(-1).total, 23);
    } finally {
      here.close();
      there.close();
    }
  }
});

test("the bands of an ensemble are the statistics of the predictions of its members", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    const members = membersAround([0.6, 0.25], 15);
    const bands = await problem.predictEnsemble(members, { points: 30, levels: [0.9], quantiles: [0.25] });
    const predictions = [];
    for (const member of members) predictions.push(await problem.predict(member, { points: 30 }));
    assert.equal(bands.members, 15);
    assert.deepEqual(bands.failures, []);
    assert.equal(bands.weighted, false);
    for (const [c, curve] of bands.curves.entries()) {
      assert.deepEqual(curve.time, predictions[0][c].time);
      assert.equal(curve.observation, null);
      for (let t = 0; t < curve.time.length; t += 1) {
        const values = predictions.map((curves) => curves[c].values[t]).sort((a, b) => a - b);
        const quantile = (q) => {
          const at = q * (values.length - 1);
          const below = Math.floor(at);
          const above = Math.min(below + 1, values.length - 1);
          return values[below] + (values[above] - values[below]) * (at - below);
        };
        const close = (a, b) => Math.abs(a - b) <= 1e-12 * Math.max(1, Math.abs(b));
        const mean = values.reduce((a, b) => a + b, 0) / values.length;
        assert.ok(close(curve.prediction.mean[t], mean));
        assert.ok(close(curve.prediction.median[t], quantile(0.5)));
        assert.ok(close(curve.prediction.bands[0].lower[t], quantile(0.05)));
        assert.ok(close(curve.prediction.bands[0].upper[t], quantile(0.95)));
        assert.ok(close(curve.prediction.quantiles[0][t], quantile(0.25)));
      }
    }
    // refusals
    await assert.rejects(problem.predictEnsemble([]), /no members/);
    await assert.rejects(problem.predictEnsemble([[0.6]]), /2 parameters/);
    await assert.rejects(problem.predictEnsemble(members, { levels: [1.5] }), /level/);
    await assert.rejects(problem.predictEnsemble(members, { level: 0.9 }), /unknown options level/);
    await assert.rejects(problem.predictEnsemble(members, { signal: AbortSignal.abort() }));
  } finally {
    problem.close();
  }
});

test("the members of a sample, of profiles and of runs, and the plot of the bands", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    const fit = await problem.fit({ starts: 4, seed: 1 });
    const sample = await problem.sample(fit.x, {
      method: "parallelTempering",
      samples: 120,
      seed: 3,
      proposal: { cov0: 0.001 },
    });
    const thinned = ensembleFromSample(sample, { burnIn: 20, thin: 4 });
    assert.deepEqual(thinned, sample.chains[0].values.slice(20).filter((_, k) => k % 4 === 0));
    assert.equal(ensembleFromSample(sample).length, 121 - sample.diagnostics.burnIn);
    assert.throws(() => ensembleFromSample(sample, { thin: 0 }), /thinning/);

    const profiles = await problem.profile(fit.x);
    const members = ensembleFromProfiles(profiles);
    assert.ok(members.length > 5);
    assert.deepEqual(members[0], Float64Array.from(profiles.x));
    for (const member of members) {
      const { llh } = await problem.evaluate(member);
      assert.ok(-llh <= profiles.threshold + 1e-6, `${-llh} ${profiles.threshold}`);
    }
    const lower = profiles.minimum + 0.25 * (profiles.threshold - profiles.minimum);
    const fewer = ensembleFromProfiles(profiles, { threshold: lower });
    assert.ok(fewer.length > 0 && fewer.length < members.length);

    const runs = [
      { x: [1, 2], objective: 10.5 },
      { x: [3, 4], objective: 10 },
      { x: [5, 6], objective: Number.NaN },
      { x: [7, 8], objective: 13 },
    ];
    assert.deepEqual(ensembleFromRuns(runs, { delta: 1 }), [Float64Array.from([3, 4]), Float64Array.from([1, 2])]);
    assert.equal(ensembleFromRuns(runs).length, 3);
    // the runs whose optimizer converged alone, the best of them the best one
    const statuses = ["RelativeCostTolerance", "MaxIterations", "PopulationConverged", "Failed"];
    const told = runs.map((run, k) => ({ ...run, status: statuses[k] }));
    assert.deepEqual(ensembleFromRuns(told, { delta: 1, converged: true }), [Float64Array.from([1, 2])]);
    assert.throws(() => ensembleFromRuns(told, { converged: "yes" }), /converged is a boolean/);
    assert.equal(ensembleFromRuns(fit.runs).length, fit.runs.filter((run) => Number.isFinite(run.objective)).length);

    const bands = await problem.predictEnsemble(members, { noise: true, points: 30 });
    const plot = await loadPlot(path.join(runtimeDir(), "plot.wasm"));
    const { predictionBands } = createFitPlots({ plot });
    const spec = predictionBands({ ...bands, measurements: problem.tables.measurements.rows });
    assert.deepEqual(
      spec.plots.map((p) => p.title),
      ["obs_a", "obs_b"],
    );
    assert.ok(plot.render(spec).startsWith("<svg"));
  } finally {
    problem.close();
  }
});

test("the bands of an ensemble of Boehm et al. 2014 on a pool", async (t) => {
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtime.modules, workers: 4, createWorker: nodeWorker });
  const problem = await openPetab({ compiler: await compiler(), pool, files: filesOf(BOEHM) });
  try {
    const members = membersAround(problem.nominal, 200);
    const began = performance.now();
    const bands = await problem.predictEnsemble(members, { noise: true });
    const seconds = (performance.now() - began) / 1000;
    t.diagnostic(`200 members in ${seconds.toFixed(2)} s (${(200 / seconds).toFixed(0)} members/s)`);
    assert.equal(bands.curves.length, 3);
    for (const curve of bands.curves) {
      assert.ok(curve.prediction.median.every((value) => Number.isFinite(value)));
      // the observation adds the variance of the noise to the one of the predictions
      for (let t = 0; t < curve.time.length; t += 1) {
        assert.ok(curve.observation.std[t] >= curve.prediction.std[t] * (1 - 1e-12));
      }
    }
  } finally {
    problem.close();
    pool.close();
  }
});
