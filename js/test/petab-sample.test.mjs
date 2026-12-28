// The sampling of the posterior of a PEtab v2 problem in the JavaScript host (`sample` of
// `petab.mjs`): the samplers of `sbmlsim-mcmc` in `compiler.wasm`, driven ask/tell, their
// batches simulated by the loader or the pool.
//
// The decisive check is that a page samples the chains of the command line to the bit
// (`sbmlsim-core petab --sample request.json --browser`, the same ask/tell of `sbmlsim-petab`
// natively, its simulations on `engine.wasm` in wasmtime), since the samplers and the
// likelihood give the same bits natively and in `compiler.wasm`. The problems are the
// conversion problem of the live demo of the documentation and the benchmark problem of Boehm
// et al. 2014 (`testdata/petab`). The comparison needs a command line built with
// the features `native` and `browser`, which CI builds.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { SAMPLE_METHODS, openPetab } from "../petab.mjs";
import { createPool } from "../pool.mjs";
import { ROOT, cli, compilerWasm, loaderRuntime, nodeWorker, tempDir } from "./helpers.mjs";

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

/** The answer of the command line to a request of `sample/1` on `engine.wasm`. */
function cliSample(directory, request) {
  const scratch = tempDir("sbmlsim-core-sample-");
  try {
    const input = path.join(scratch, "request.json");
    const output = path.join(scratch, "answer.json");
    writeFileSync(input, JSON.stringify(request));
    execFileSync(cli(), ["petab", path.join(directory, "problem.yaml"), "--sample", input, "--browser", "-o", output], {
      stdio: ["ignore", "ignore", "pipe"],
    });
    return JSON.parse(readFileSync(output, "utf8"));
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

/** Asserts that the samples of a page are the ones of the command line, bit for bit. */
function assertSameChains(page, native, label) {
  assert.equal(page.iterations, native.iterations, label);
  assert.equal(page.evaluations, native.evaluations, label);
  assert.equal(page.chains.length, native.chains.length, label);
  for (const [k, chain] of page.chains.entries()) {
    const expected = native.chains[k];
    assert.deepEqual(chain.x, expected.x.map((row) => Float64Array.from(row)), `${label}: the chain ${k}`);
    assert.deepEqual(chain.values, native.values[k].map((row) => Float64Array.from(row)), `${label}: the values ${k}`);
    assert.deepEqual(chain.logPosterior, Float64Array.from(expected.log_posterior), `${label}: the posterior ${k}`);
    assert.equal(chain.acceptance, expected.acceptance, label);
    assert.equal(chain.beta, expected.beta, label);
  }
  assert.deepEqual(page.swapRates, Float64Array.from(native.swap_rates), label);
  assert.equal(page.diagnostics.burnIn, native.diagnostics.burn_in, label);
  assert.deepEqual(page.diagnostics.ess, Float64Array.from(native.diagnostics.ess), label);
  if (native.nuts === undefined) {
    assert.equal(page.nuts, undefined, label);
  } else {
    assert.deepEqual(
      page.nuts,
      {
        tuned: native.nuts.tuned,
        divergences: native.nuts.divergences,
        stepSize: Float64Array.from(native.nuts.step_size),
        gradients: native.nuts.gradients,
      },
      label,
    );
  }
}

/** The settings of a request of `sample/1` and the options of `sample` of a method. */
function settingsOf(method, samples) {
  const metropolis = method !== "ensemble" && method !== "nuts";
  const settings = { method: method.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`), samples, seed: 9 };
  const options = { method, samples, seed: 9 };
  if (metropolis) {
    settings.proposal = { cov0: 0.001 };
    options.proposal = { cov0: 0.001 };
  }
  if (method === "nuts") {
    // two chains of a short adaptation, the gradients of the forward sensitivities
    settings.nuts = { chains: 2, tune: 60, mass_matrix: "diagonal" };
    options.nuts = { chains: 2, tune: 60, massMatrix: "diagonal" };
  }
  return { settings, options };
}

test("a page samples the chains of the command line to the bit", async () => {
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtime.modules, workers: 3, createWorker: nodeWorker });
  const here = await openPetab({ compiler: await compiler(), runtime, files: filesOf(DEMO) });
  const there = await openPetab({ compiler: await compiler(), pool, files: filesOf(DEMO) });
  try {
    const x = [0.5, 0.3];
    for (const method of SAMPLE_METHODS) {
      const { settings, options } = settingsOf(method, 150);
      const native = cliSample(DEMO, { contract: "sample/1", starts: [x], settings });
      const loader = await here.sample(x, options);
      assertSameChains(loader, native, `${method} on the loader`);
      const workers = await there.sample(x, options);
      assertSameChains(workers, native, `${method} on a pool`);
      assert.equal(loader.method, method);
      assert.equal(loader.settings.method, method);
    }
  } finally {
    here.close();
    there.close();
    pool.close();
  }
});

test("a sampling reports its batches and keeps to the bounds", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    const { x } = await problem.fit();
    const progress = [];
    const sampled = await problem.sample(x, {
      method: "parallelTempering",
      samples: 300,
      proposal: { cov0: 0.001 },
      tempering: { chains: 3, betaInit: "exponentialDecay", maxTemp: 100 },
      onProgress: (step) => progress.push(step),
    });
    assert.deepEqual(sampled.parameters, problem.parameters);
    assert.deepEqual(sampled.scales, ["log10", "log10"]);
    assert.equal(sampled.chains.length, 3);
    assert.equal(sampled.swapRates.length, 2);
    assert.deepEqual(sampled.settings.tempering.betas.length, 3);
    assert.equal(sampled.settings.tempering.betaInit, undefined, "the echo spells the betas out");
    // the starts, then one batch per iteration
    assert.equal(progress.length, 301);
    assert.equal(progress[0].iterations, 0);
    assert.equal(progress[0].evaluations, 1);
    assert.equal(progress.at(-1).iterations, 300);
    assert.equal(progress.at(-1).x.length, 3);
    assert.ok(progress.at(-1).acceptance instanceof Float64Array);
    const chain = sampled.chains[0];
    assert.equal(chain.x.length, 301);
    assert.deepEqual(chain.values[0], Float64Array.from(x));
    for (const [k, row] of chain.x.entries()) {
      for (const [j, value] of row.entries()) {
        assert.ok(value >= sampled.lower[j] && value <= sampled.upper[j]);
        assert.ok(Math.abs(chain.values[k][j] - 10 ** value) <= 1e-12 * chain.values[k][j]);
      }
    }
    assert.ok(sampled.diagnostics.ess.every((ess) => ess > 0));
    // the posterior is around the best fit
    for (const [j, value] of x.entries()) {
      const after = chain.x.slice(sampled.diagnostics.burnIn).map((row) => row[j]);
      const mean = after.reduce((a, b) => a + b, 0) / after.length;
      assert.ok(Math.abs(mean - Math.log10(value)) < 0.05, `${problem.parameters[j]} ${mean}`);
    }
  } finally {
    problem.close();
  }
});

test("a sampling which is aborted answers the iterations it completed", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    const options = { method: "ensemble", samples: 200, seed: 4 };
    const full = await problem.sample([0.5, 0.3], options);
    const controller = new AbortController();
    const stopped = await problem.sample([0.5, 0.3], {
      ...options,
      // after the first half of the 31st iteration
      onProgress: ({ iterations }) => iterations === 30 && controller.abort(),
      signal: controller.signal,
    });
    assert.equal(stopped.stopped, true);
    assert.equal(stopped.iterations, 30);
    for (const [k, chain] of stopped.chains.entries()) {
      assert.deepEqual(chain.x, full.chains[k].x.slice(0, 31));
    }
    assert.equal(full.stopped, false);
    // a time of 0 stops after the starts
    const late = await problem.sample([0.5, 0.3], { samples: 100, maxSeconds: 0 });
    assert.equal(late.iterations, 0);
    assert.equal(late.stopped, true);
    // an aborted signal stops before the sampling starts, unknown options are refused
    await assert.rejects(problem.sample([0.5, 0.3], { signal: AbortSignal.abort() }));
    await assert.rejects(problem.sample([0.5, 0.3], { walkers: 4 }), /unknown options walkers/);
    await assert.rejects(problem.sample([0.5, 0.3], { method: "gibbs" }), /method is one of/);
    await assert.rejects(problem.sample([0.5, 0.3], { ensemble: { walkers: 4 } }), /the method adaptive_metropolis has no walkers/);
  } finally {
    problem.close();
  }
});

test("a sampling yields to its host between its batches without a timer", async () => {
  // a timeout of 0 waits at least 1 ms in Node and 4 ms in a browser once timeouts nest, longer
  // than the simulations of a batch of a small problem; without `scheduler.yield` a page yields
  // by `setImmediate` of Node, else by a message to a channel of its own
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  const { setTimeout: timeout, setImmediate: immediate, MessageChannel: Channel } = globalThis;
  const calls = { timeout: 0, immediate: 0, channel: 0 };
  globalThis.setTimeout = (...args) => {
    calls.timeout += 1;
    return timeout(...args);
  };
  globalThis.setImmediate = (...args) => {
    calls.immediate += 1;
    return immediate(...args);
  };
  globalThis.MessageChannel = class extends Channel {
    constructor() {
      super();
      calls.channel += 1;
    }
  };
  try {
    assert.equal(globalThis.scheduler?.yield, undefined, "Node has no scheduler.yield");
    const options = { method: "adaptiveMetropolis", samples: 50, seed: 3, proposal: { cov0: 0.001 } };
    const expected = await problem.sample([0.5, 0.3], options);
    assert.ok(calls.immediate > 0);
    assert.deepEqual(calls, { timeout: 0, immediate: calls.immediate, channel: 0 });
    globalThis.setImmediate = undefined;
    const sampled = await problem.sample([0.5, 0.3], options);
    assert.ok(calls.channel > 0);
    assert.equal(calls.timeout, 0);
    assert.deepEqual(sampled.chains, expected.chains);
  } finally {
    globalThis.setTimeout = timeout;
    globalThis.setImmediate = immediate;
    globalThis.MessageChannel = Channel;
    problem.close();
  }
});

test("a sampling of Boehm et al. 2014 on a pool", async (t) => {
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtime.modules, workers: 4, createWorker: nodeWorker });
  const problem = await openPetab({ compiler: await compiler(), pool, files: filesOf(BOEHM) });
  try {
    const { x } = await problem.fit();
    for (const method of ["adaptiveMetropolis", "parallelTempering", "ensemble"]) {
      const { options } = settingsOf(method, 100);
      const began = performance.now();
      const sampled = await problem.sample(x, options);
      const seconds = (performance.now() - began) / 1000;
      const samples = sampled.chains.length * sampled.iterations;
      t.diagnostic(
        `${method}: ${samples} samples of ${sampled.evaluations} evaluations in ${seconds.toFixed(2)} s ` +
          `(${(samples / seconds).toFixed(0)} samples/s)`,
      );
      assert.equal(sampled.iterations, 100);
      assert.ok(sampled.chains[0].logPosterior.every((value) => Number.isFinite(value)));
    }
  } finally {
    problem.close();
    pool.close();
  }
});
