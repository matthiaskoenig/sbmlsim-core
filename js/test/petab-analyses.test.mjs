// The analyses of a PEtab v2 problem in the JavaScript host (`profile`, `fisher`, `sensitivity`
// and `predict` of `petab.mjs`): the Rust of `sbmlsim-petab` in `compiler.wasm`, its
// simulations run by the loader or the pool, and their answers the inputs of the plots of a
// fit. The problems are the conversion problem of the live demo of the documentation
// (`docs/demo/conversion`) and the benchmark problem of Boehm et al. 2014 (`testdata/petab`).

import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { openPetab } from "../petab.mjs";
import { createFitPlots, loadPlot } from "../plot.mjs";
import { createPool } from "../pool.mjs";
import { ROOT, compilerWasm, loaderRuntime, nodeWorker, runtimeDir } from "./helpers.mjs";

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

let plotsPromise = null;
async function fitPlots() {
  plotsPromise ??= loadPlot(path.join(runtimeDir(), "plot.wasm"));
  const plot = await plotsPromise;
  return { plot, plots: createFitPlots({ plot }) };
}

async function demo(options = {}) {
  return openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO), ...options });
}

test("a page walks the profiles of the optimum and reports every point once", async () => {
  const problem = await demo();
  try {
    const { x } = await problem.fit();
    const points = [];
    const profiles = await problem.profile(x, { onPoint: (point) => points.push(point) });
    assert.deepEqual(profiles.parameters, problem.parameters);
    assert.deepEqual(profiles.x, x);
    assert.equal(profiles.level, 0.95);
    assert.ok(Math.abs(profiles.threshold - profiles.minimum - 3.841458820694124 / 2) < 1e-9);
    for (const profile of profiles.profiles) {
      assert.equal(profile.identifiability, "identifiable", profile.parameter);
      assert.ok(profile.values instanceof Float64Array);
      const [lower, upper] = profile.interval;
      assert.ok(lower < profile.value && profile.value < upper, `${profile.parameter} ${profile.interval}`);
      // the objective rises to the threshold at both ends of the interval
      assert.ok(Math.max(...profile.objectives) >= profiles.threshold - 1e-6, profile.parameter);
    }
    // every point of every profile once, the optimum aside, with the scans done of all
    const walked = profiles.profiles.reduce((sum, { values }) => sum + values.length - 1, 0);
    assert.equal(points.length, walked);
    assert.equal(points.at(-1).scansDone, points.at(-1).scans);
    assert.equal(points.at(-1).scans, 2 * problem.parameters.length);
    for (const point of points) {
      const profile = profiles.profiles.find(({ parameter }) => parameter === point.parameter);
      assert.ok(profile.values.includes(point.value), `${point.parameter} ${point.value}`);
      assert.ok(point.x instanceof Float64Array);
    }
    // the answer is the input of the plot of the profiles as it is
    const { plot, plots } = await fitPlots();
    assert.ok(plot.render(plots.profiles(profiles)).startsWith("<svg"));

    // a parameter the problem does not estimate is refused
    await assert.rejects(problem.profile(x, { parameters: ["k9"] }), /k9/);
    await assert.rejects(problem.profile(x, { maxPoint: 3 }), /unknown options maxPoint/);
  } finally {
    problem.close();
  }
});

test("the Fisher information of a page is J'J of the central differences of its residuals", async () => {
  const problem = await demo();
  try {
    const { x } = await problem.fit();
    const fisher = await problem.fisher(x);
    assert.equal(fisher.jacobian, "central_differences");
    assert.equal(fisher.rank, 2);
    assert.deepEqual(fisher.scales, ["log10", "log10"]);
    // the residuals of the data at points of the steps of its jacobian, in log10
    const data = problem.tables.measurements.rows.map((row) => Number(row.measurement));
    const residuals = async (point) => {
      const { simulated, sigma } = await problem.evaluate(point);
      return data.map((value, k) => (simulated[k] - value) / sigma[k]);
    };
    const h = fisher.step;
    const columns = [];
    for (let k = 0; k < x.length; k += 1) {
      const up = Float64Array.from(x);
      const down = Float64Array.from(x);
      up[k] = 10 ** (Math.log10(x[k]) + h);
      down[k] = 10 ** (Math.log10(x[k]) - h);
      const [a, b] = [await residuals(up), await residuals(down)];
      columns.push(a.map((value, i) => (value - b[i]) / (2 * h)));
    }
    for (let i = 0; i < x.length; i += 1) {
      for (let j = 0; j < x.length; j += 1) {
        const expected = columns[i].reduce((sum, value, k) => sum + value * columns[j][k], 0);
        const got = fisher.information[i][j];
        assert.ok(Math.abs(got - expected) < 1e-9 * Math.abs(expected), `${i} ${j}: ${got} ${expected}`);
      }
    }
    assert.ok(fisher.standardErrors.every((error) => error > 0));
    assert.ok(Math.abs(fisher.correlation[0][0] - 1) <= 2 * Number.EPSILON);
    const [lower, upper] = fisher.intervals[0];
    assert.ok(lower < x[0] && x[0] < upper);
    const { plot, plots } = await fitPlots();
    assert.ok(plot.render(plots.correlation(fisher)).startsWith("<svg"));
    await assert.rejects(problem.fisher(x, { jacobian: "sensitivities" }), TypeError);
  } finally {
    problem.close();
  }
});

test("a pool computes the global sensitivity of a problem with the bits of the loader", async () => {
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtime.modules, workers: 3, createWorker: nodeWorker });
  try {
    const here = await demo();
    const there = await openPetab({ compiler: await compiler(), pool, files: filesOf(DEMO) });
    const options = { samples: 64, observables: ["obs_a", "obs_b"], seed: 3 };
    const progress = [];
    const a = await here.sensitivity({ ...options, onProgress: (step) => progress.push(step) });
    const b = await there.sensitivity(options);
    assert.deepEqual(b, a);
    assert.equal(a.method, "sobol");
    assert.equal(a.evaluations, 64 * 4);
    assert.equal(a.failed, 0);
    assert.deepEqual(a.scales, ["log10", "log10"]);
    assert.deepEqual(
      a.outputs.map(({ name }) => name),
      ["objective", "obs_a", "obs_b"],
    );
    // the intervals of the bootstrap are those of a single output, not of an observable over
    // its measurements
    assert.ok(a.outputs[0].S1Conf instanceof Float64Array);
    assert.equal(a.outputs[1].S1Conf, undefined);
    for (const output of a.outputs) {
      assert.ok(output.S1 instanceof Float64Array);
      assert.ok(output.S1Sd instanceof Float64Array);
      assert.ok(output.STSd instanceof Float64Array);
      assert.ok(output.S1Sd.every((sd) => sd >= 0));
      assert.ok(output.ST.every((value) => value > -0.2 && value < 1.5), `${output.name} ${output.ST}`);
    }
    assert.equal(a.observables.length, 2);
    assert.equal(a.observables[0].S1.length, 2, "a row per parameter");
    assert.equal(progress.at(-1).done, progress.at(-1).total);
    assert.equal(progress.at(-1).total, 64 * 4);
    const { plot, plots } = await fitPlots();
    const svg = plot.render(plots.sensitivity(a));
    assert.ok(svg.includes("obs_b"));
    assert.ok(svg.includes("bootstrap SD"));

    const morris = await here.sensitivity({ method: "morris", samples: 16, objective: false, observables: ["obs_a"] });
    assert.equal(morris.evaluations, 16 * 3);
    assert.ok(morris.outputs[0].muStar instanceof Float64Array);
    assert.equal(morris.outputs[0].S1, undefined);
    here.close();
    there.close();
  } finally {
    pool.close();
  }
});

test("a prediction is every observable on a grid of times through the measured ones", async () => {
  const problem = await demo();
  try {
    const { x } = await problem.fit();
    const curves = await problem.predict(x, { points: 60 });
    const evaluation = await problem.evaluate(x);
    const rows = problem.tables.measurements.rows;
    assert.deepEqual(
      [...new Set(curves.map(({ observable }) => observable))].sort(),
      ["obs_a", "obs_b"],
    );
    for (const curve of curves) {
      assert.ok(curve.time.length >= 60);
      assert.equal(curve.sigma.length, curve.time.length);
      assert.equal(curve.distribution, "normal");
      // The dose at t=5 has a row immediately before and after the jump.
      assert.ok(curve.time.every((t, k) => k === 0 || t >= curve.time[k - 1]));
      assert.deepEqual([...curve.time.filter((t, k) => k > 0 && t === curve.time[k - 1])], [5]);
      // the curve at a measured time is the simulated value of the measurement
      for (const [k, row] of rows.entries()) {
        if (row.observableId !== curve.observable || row.experimentId !== curve.experiment) continue;
        const at = curve.time.lastIndexOf(Number(row.time));
        assert.ok(at >= 0, `${row.time}`);
        assert.ok(Math.abs(curve.sigma[at] - evaluation.sigma[k]) < 1e-9);
        assert.ok(Math.abs(curve.values[at] - evaluation.simulated[k]) < 1e-9, `${curve.observable} ${row.time}`);
      }
    }
    const { plot, plots } = await fitPlots();
    const measurements = rows.map((row) => ({ ...row, time: Number(row.time), measurement: Number(row.measurement) }));
    const spec = plots.observables({ measurements, simulated: evaluation.simulated, sigma: evaluation.sigma, curves });
    assert.ok(spec.plots.every((panel) => panel.elements.some(({ kind }) => kind === "area")));
    assert.ok(plot.render(spec).startsWith("<svg"));
  } finally {
    problem.close();
  }
});

test("an aborted analysis rejects with the reason of its signal", async () => {
  const problem = await demo();
  try {
    const { x } = await problem.fit();
    const reason = new Error("stopped by the page");
    const profiling = new AbortController();
    let points = 0;
    await assert.rejects(
      problem.profile(x, {
        signal: profiling.signal,
        onPoint: () => {
          points += 1;
          if (points === 2) profiling.abort(reason);
        },
      }),
      (error) => error === reason,
    );
    assert.equal(points, 2);
    const sampling = new AbortController();
    await assert.rejects(
      problem.sensitivity({
        samples: 512,
        signal: sampling.signal,
        onProgress: () => sampling.abort(reason),
      }),
      (error) => error === reason,
    );
    const fisher = new AbortController();
    fisher.abort(reason);
    await assert.rejects(problem.fisher(x, { signal: fisher.signal }), (error) => error === reason);
    // the problem is not broken by an aborted analysis
    assert.equal((await problem.fisher(x)).rank, 2);
  } finally {
    problem.close();
  }
});

test("the analyses of Boehm et al. 2014 on a pool", async (t) => {
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtime.modules, workers: 4, createWorker: nodeWorker });
  const problem = await openPetab({ compiler: await compiler(), pool, files: filesOf(BOEHM) });
  try {
    const seconds = (began) => ((performance.now() - began) / 1000).toFixed(2);
    let began = performance.now();
    const { x, objective } = await problem.fit();
    t.diagnostic(`fit ${seconds(began)} s, objective ${objective.toFixed(3)}`);
    began = performance.now();
    const fisher = await problem.fisher(x);
    t.diagnostic(`fisher ${seconds(began)} s, rank ${fisher.rank} of ${x.length}`);
    began = performance.now();
    const parameters = problem.parameters.slice(0, 3);
    const profiles = await problem.profile(x, { parameters });
    t.diagnostic(
      `profiles of ${parameters.length} parameters ${seconds(began)} s: ${profiles.profiles
        .map((p) => `${p.parameter} ${p.values.length} points ${p.identifiability}`)
        .join(", ")}`,
    );
    assert.ok(Math.abs(profiles.minimum - objective) < 1e-3 * Math.abs(objective));
    began = performance.now();
    const sobol = await problem.sensitivity({ samples: 256, observables: ["pSTAT5A_rel"] });
    t.diagnostic(`sobol of ${sobol.evaluations} evaluations ${seconds(began)} s, ${sobol.failed} failed`);
    assert.equal(sobol.evaluations, 256 * (problem.parameters.length + 2));
    began = performance.now();
    const curves = await problem.predict(x);
    t.diagnostic(`prediction ${seconds(began)} s`);
    assert.equal(curves.length, 3);
    const { plot, plots } = await fitPlots();
    for (const spec of [plots.profiles(profiles), plots.correlation(fisher), plots.sensitivity(sobol)]) {
      assert.ok(plot.render(spec).startsWith("<svg"));
    }
  } finally {
    problem.close();
    pool.close();
  }
});

test("the analyses of Boehm et al. 2014 stay within the queue of a small pool", async () => {
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtime.modules, workers: 2, maxQueuedJobs: 16, createWorker: nodeWorker });
  const problem = await openPetab({ compiler: await compiler(), pool, files: filesOf(BOEHM) });
  try {
    // a batch of the design is hundreds of simulations, the walk of the profiles asks for the
    // points of every scan at once, and a prediction for every experiment: all of them wait
    // for the queue instead of overflowing it
    const sobol = await problem.sensitivity({ samples: 64, observables: ["pSTAT5A_rel"] });
    assert.equal(sobol.evaluations, 64 * (problem.parameters.length + 2));
    assert.equal(sobol.failed, 0);
    const { x } = await problem.fit();
    const profiles = await problem.profile(x, { parameters: problem.parameters.slice(0, 2), maxPoints: 6 });
    assert.equal(profiles.profiles.length, 2);
    assert.equal((await problem.predict(x)).length, 3);
  } finally {
    problem.close();
    pool.close();
  }
});
