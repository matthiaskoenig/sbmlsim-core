// The fit of a PEtab v2 problem in the JavaScript host (`problem.fit` of `petab.mjs`): the
// optimizer of `sbmlsim-fit` in `compiler.wasm`, driven ask/tell, its simulations run by the
// loader or the pool.
//
// The decisive check is that a page fits a problem as the command line does
// (`sbmlsim-core petab --fit`, `Executor::fit` of `sbmlsim-petab`): the same optimum, the same
// objective and the same counts, bit for bit, since both run the optimizer of `sbmlsim-fit` on
// the same evaluations of `engine.wasm`. The problems are the conversion problem of the live
// demo of the documentation (`docs/demo/conversion`) and every case of the PEtab test suite
// whose fit the engine carries (see `petab.test.mjs` for where the cases come from). The
// comparison needs a command line built with the feature `native`, which CI builds.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { FIT_METHODS } from "../fitproblem.mjs";
import { openPetab } from "../petab.mjs";
import { createPool } from "../pool.mjs";
import { ROOT, cli, compilerWasm, loaderRuntime, nodeWorker } from "./helpers.mjs";

/** The commit of the PEtab test suite, `COMMIT` of `crates/petab/tests/testsuite.rs`. */
const SUITE_COMMIT = "d09985e7bb03280b461599a24337137533d931e2";

/** The statuses of a fit which stopped at a tolerance of its step or of its cost. */
const CONVERGED = /^Relative(Cost|Param|CostAndParam)Tolerance$/;

/** The statuses of a trust region which converged, its gradient as well. */
const CONVERGED_OR_GRADIENT = /^(SolverConverged|Relative(Cost|Param|CostAndParam)Tolerance)$/;

/**
 * The cases of the PEtab test suite whose objective has no minimum: the noise of their
 * observable is estimated with a lower bound of zero and runs to it, so the fits stop at the
 * tolerance of their step on the way, where the rounding of their simulations takes them.
 */
const NO_MINIMUM = new Set(["v2.0.0/sbml/0015", "v2.0.0/sbml/0021", "v1.0.0-converted/sbml/0015"]);

/** The conversion problem of the live demo of the documentation. */
const DEMO = path.join(ROOT, "docs", "demo", "conversion");

/**
 * The problem of relative data of the tests of the hierarchical fit of `sbmlsim-petab`
 * (`crates/petab/tests/hierarchical.rs`): offsets, scalings and sigmas of its observables.
 */
const HIERARCHICAL = path.join(ROOT, "crates", "petab", "tests", "data", "hierarchical");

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

/** Whether the command line has the command `petab` (a build with the feature `native`). */
function cliHasPetab() {
  try {
    execFileSync(cli(), ["petab", "--help"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

/** The fit of the command line: the values by id, the objective, the evaluations, the status. */
function cliFit(yaml, flags = []) {
  const output = execFileSync(cli(), ["petab", yaml, "--fit", ...flags, "--threads", "2"], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
  const line = output.split("\n").find((text) => text.includes(" evaluations in "));
  const match = /^(.*) after (\d+) evaluations in \S+ s, objective (\S+) \((.*)\)$/.exec(line);
  assert.ok(match, output);
  const values = Object.fromEntries(
    match[1].split(", ").map((pair) => {
      const [id, value] = pair.split(" = ");
      return [id, Number(value)];
    }),
  );
  return { values, evaluations: Number(match[2]), objective: Number(match[3]), status: match[4] };
}

/**
 * Asserts that a fit of a page is the fit of the command line: the same optimum and objective
 * to the tolerance of a fit.
 *
 * The command line fits on the native engine of the batch and the page on `engine.wasm`, whose
 * doubles may differ in their last bits (a function of the math library is `mathlib.wasm` in
 * the one and the one of the platform in the other), so the paths of the two optimizers may
 * part at their last iterations. The objectives agree to `1e-8`, and so do the optima: their
 * values to `1e-4`, or, where the data does not determine a parameter and the optimizers ended
 * at two points of a valley of the likelihood, the likelihoods of the two points. A fit whose
 * objective has no minimum (a noise which is estimated runs to zero, `NO_MINIMUM`) and a fit
 * which fails (`SolverFailed`) end where their rounding takes them, and are held to their status
 * alone. The record says how often the two
 * were the same to the bit.
 */
async function assertCliFit(problem, fit, expected, name, record = {}) {
  const parameters = problem.parameters;
  assert.equal(fit.status, expected.status, `${name}: the status`);
  const same = parameters.every((id, k) => fit.x[k] === expected.values[id]) && fit.objective === expected.objective;
  record.exact = (record.exact ?? 0) + (same ? 1 : 0);
  if (expected.status === "SolverFailed" || NO_MINIMUM.has(name)) return;
  const objective = Math.abs(fit.objective - expected.objective) / Math.max(Math.abs(expected.objective), 1);
  record.objective = Math.max(record.objective ?? 0, objective);
  assert.ok(objective < 1e-8, `${name}: the objective ${fit.objective} != ${expected.objective}`);
  const cliX = parameters.map((id) => expected.values[id]);
  const apart = parameters.some(
    (id, k) => Math.abs(fit.x[k] - cliX[k]) > 1e-4 * Math.max(Math.abs(cliX[k]), 1e-6),
  );
  if (apart) {
    const here = await problem.evaluate(fit.x);
    const there = await problem.evaluate(cliX);
    const llh = Math.abs(here.llh - there.llh) / Math.max(Math.abs(there.llh), 1);
    record.valleys = (record.valleys ?? 0) + 1;
    assert.ok(llh < 1e-8, `${name}: the optimum ${fit.x} != ${cliX}`);
  }
}

test("a page fits the problem of the demo as the command line does", async (t) => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    const steps = [];
    const fit = await problem.fit({ onStep: (step) => steps.push(step) });
    // the optimum is better than the nominal values, and inside the bounds
    const nominal = await problem.evaluate();
    assert.ok(-fit.objective > nominal.llh, `${fit.objective} ${nominal.llh}`);
    assert.ok(fit.x.every((value, k) => value > problem.lower[k] && value < problem.upper[k]), `${fit.x}`);
    assert.ok(fit.iterations > 2, fit.status);
    // the step and the cost are tested at the tolerance of the integrator, so the fit stops
    // where its simulations stop telling the points apart instead of chasing their noise
    assert.match(fit.status, CONVERGED);
    assert.equal(fit.runs.length, 1);
    assert.deepEqual(fit.start, problem.nominal);
    // the objective is the negative log-likelihood of PEtab at the optimum
    const evaluation = await problem.evaluate(fit.x);
    assert.ok(Math.abs(fit.objective + evaluation.llh) < 1e-9, `${fit.objective} ${evaluation.llh}`);
    // the start, then the steps: the simulations of every one reported
    assert.ok(steps.length >= fit.iterations, `${steps.length}`);
    assert.equal(steps.at(-1).simulations, fit.simulations);
    assert.ok(steps.every((step, k) => step.step === k + 1 && step.start === 0));
    // the trace of a run: its cost at the start and after every iteration, the last its cost
    assert.ok(fit.trace instanceof Float64Array);
    assert.equal(fit.trace.length, fit.iterations + 1);
    assert.equal(fit.trace.at(-1), fit.cost);
    assert.deepEqual(fit.runs[0].trace, fit.trace);
    assert.ok(Math.abs(fit.trace[0] - fit.offset + nominal.llh) < 1e-9 * Math.abs(nominal.llh), `${fit.trace[0]}`);
    assert.ok(fit.trace.every((cost, k) => k === 0 || cost <= fit.trace[k - 1]), `${fit.trace}`);
    // every step reports the cost of the iteration its run is at, from its first evaluation on
    assert.equal(steps[0].cost, null);
    assert.equal(steps[0].iteration, null);
    for (const step of steps.filter(({ cost }) => cost !== null)) {
      assert.equal(step.cost, fit.trace[step.iteration], `${step.step}`);
      assert.equal(step.objective, step.cost - fit.offset);
    }
    // the step which ends the run says so
    assert.deepEqual(steps.map(({ done }) => done), [...Array(steps.length - 1).fill(false), true]);
    assert.equal(steps.at(-1).iteration, fit.iterations);
    assert.equal(steps.at(-1).cost, fit.cost);
    assert.equal(steps.at(-1).objective, fit.objective);
    if (!cliHasPetab()) {
      if (process.env.SBMLSIM_CORE_REQUIRE_CASES) throw new Error("the command line has no command petab");
      t.diagnostic("the command line has no command petab (build it with --features native)");
      return;
    }
    const expected = cliFit(path.join(DEMO, "problem.yaml"));
    await assertCliFit(problem, fit, expected, "demo");
  } finally {
    problem.close();
  }
});

test("a page fits a problem hierarchically as the command line does", async (t) => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(HIERARCHICAL) });
  try {
    const steps = [];
    const fit = await problem.fit({ hierarchical: true, maxIterations: 500, onStep: (step) => steps.push(step) });
    const sensitive = await problem.fit({ hierarchical: true, jacobian: "sensitivities", maxIterations: 500 });
    assert.ok(Math.abs(sensitive.objective - fit.objective) < 1e-6 * Math.abs(fit.objective));
    const full = await problem.fit({ maxIterations: 500 });
    assert.deepEqual(fit.innerParameters, ["scale_a", "offset_a", "sigma_a", "scale_b", "offset_c", "sigma_d"]);
    assert.deepEqual(full.innerParameters, []);
    // every estimated parameter, the inner ones at their optimum: the optimum of the full fit
    assert.equal(fit.x.length, problem.parameters.length);
    assert.ok(Math.abs(fit.objective - full.objective) < 1e-6 * Math.abs(full.objective), `${fit.objective} ${full.objective}`);
    assert.ok(fit.x.every((value, k) => Math.abs(value - full.x[k]) < 1e-3 * Math.max(Math.abs(value), 1)), `${fit.x} ${full.x}`);
    assert.ok(fit.iterations < full.iterations, `${fit.iterations} ${full.iterations}`);
    const evaluation = await problem.evaluate(fit.x);
    assert.ok(Math.abs(fit.objective + evaluation.llh) < 1e-9 * Math.abs(fit.objective), `${fit.objective} ${evaluation.llh}`);
    // the last step simulates the optimum for its inner parameters, and ends the run
    assert.equal(steps.at(-1).done, true);
    assert.equal(steps.at(-1).cost, fit.cost);
    assert.equal(steps.at(-1).simulations, fit.simulations);
    await assert.rejects(problem.fit({ hierarchical: "yes" }), /hierarchical is a boolean/);
    // its trust region takes a BFGS model; the Gauss-Newton one reaches the same optimum
    const gaussNewton = await problem.fit({ hierarchical: true, maxIterations: 500, hessian: "gaussNewton" });
    assert.ok(
      Math.abs(gaussNewton.objective - fit.objective) < 1e-6 * Math.abs(fit.objective),
      `${gaussNewton.objective} ${fit.objective}`,
    );
    await assert.rejects(problem.fit({ hierarchical: true, hessian: "newton" }), /hessian is "gaussNewton" or "bfgs"/);
    // either subproblem of the trust region reaches the optimum
    for (const subproblem of ["exact", "twoDimensional"]) {
      const solved = await problem.fit({ hierarchical: true, maxIterations: 500, subproblem });
      assert.ok(
        Math.abs(solved.objective - fit.objective) < 1e-6 * Math.abs(fit.objective),
        `${subproblem}: ${solved.objective} ${fit.objective}`,
      );
    }
    await assert.rejects(problem.fit({ subproblem: "cg" }), /subproblem is "exact" or "twoDimensional"/);
    if (!cliHasPetab()) {
      if (process.env.SBMLSIM_CORE_REQUIRE_CASES) throw new Error("the command line has no command petab");
      t.diagnostic("the command line has no command petab (build it with --features native)");
      return;
    }
    const expected = cliFit(path.join(HIERARCHICAL, "problem.yaml"), ["--hierarchical"]);
    const record = {};
    await assertCliFit(problem, await problem.fit({ hierarchical: true }), expected, "hierarchical", record);
    t.diagnostic(`the same as the command line to the bit: ${record.exact === 1}`);
  } finally {
    problem.close();
  }
});

test("a hierarchical fit of a problem which marks no inner parameter is refused", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    await assert.rejects(problem.fit({ hierarchical: true }), /marks no estimated parameter/);
  } finally {
    problem.close();
  }
});

test("the explicit tolerances of a fit win over the ones of the integrator", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    const fit = await problem.fit();
    // tolerances below the noise of the integrator take more evaluations to the same optimum
    const tight = await problem.fit({ gradientTolerance: 1e-15, stepTolerance: 1e-15, costTolerance: 1e-15 });
    assert.ok(tight.evaluations > fit.evaluations, `${tight.evaluations} ${fit.evaluations}`);
    assert.ok(Math.abs(tight.objective - fit.objective) < 1e-9 * Math.abs(tight.objective), `${tight.objective} ${fit.objective}`);
    // and loose ones stop it at its first step which changes the cost by less
    const loose = await problem.fit({ costTolerance: 0.5 });
    assert.equal(loose.status, "RelativeCostTolerance");
    assert.ok(loose.evaluations < fit.evaluations, `${loose.evaluations} ${fit.evaluations}`);
  } finally {
    problem.close();
  }
});

test("a sensitivity fit needs one simulation per condition and Jacobian", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO), options: { parameterJacobian: true } });
  try {
    const differences = await problem.fit({ jacobian: "differenceQuotient" });
    const simulate = problem.engine.simulate.bind(problem.engine);
    let sensitive = 0;
    problem.engine.simulate = async (...args) => {
      const tables = await simulate(...args);
      sensitive += tables.filter((t) => t.sensitivities).length;
      return tables;
    };
    const fit = await problem.fit({ jacobian: "sensitivities" });
    assert.match(fit.status, CONVERGED);
    assert.ok(fit.jacobians > 0);
    assert.equal(sensitive, fit.jacobians * problem.nSimulations);
    assert.ok(fit.simulations < differences.simulations);
    assert.ok(Math.abs(fit.objective - differences.objective) < 1e-6);
    await assert.rejects(problem.fit({ jacobian: "unknown" }), /jacobian/);
  } finally {
    problem.close();
  }
});

test("a pool fits a problem with the bits of the loader", async () => {
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtime.modules, workers: 3, createWorker: nodeWorker });
  try {
    const here = await openPetab({ compiler: await compiler(), runtime, files: filesOf(DEMO) });
    const there = await openPetab({ compiler: await compiler(), pool, files: filesOf(DEMO) });
    for (const options of [
      { jacobian: "sensitivities" },
      { algorithm: "levenbergMarquardt", jacobian: "sensitivities" },
      {},
      { algorithm: "levenbergMarquardt" },
      { starts: 3, seed: 5 },
      // a generation of a population is one step on the workers
      { algorithm: { cmaEs: { seed: 3 } }, maxIterations: 20 },
      { algorithm: "lbfgsb", maxIterations: 20 },
    ]) {
      const a = await here.fit(options);
      const b = await there.fit(options);
      assert.deepEqual(b.x, a.x);
      assert.equal(b.objective, a.objective);
      assert.equal(b.evaluations, a.evaluations);
      assert.equal(b.simulations, a.simulations);
    }
    here.close();
    there.close();
  } finally {
    pool.close();
  }
});

test("a fit of several starts gives the best of their runs", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    const ended = [];
    const fit = await problem.fit({ starts: 4, seed: 1, onStep: (step) => step.done && ended.push(step) });
    assert.equal(fit.runs.length, 4);
    // every run reports its end once, with its cost
    assert.deepEqual(ended.map(({ start }) => start).sort(), [0, 1, 2, 3]);
    for (const step of ended) assert.equal(step.cost, fit.runs[step.start].cost);
    assert.deepEqual(fit.runs[0].start, problem.nominal);
    for (const run of fit.runs.slice(1)) {
      for (const [k, value] of run.start.entries()) {
        assert.ok(value >= problem.lower[k] && value <= problem.upper[k], `${run.start}`);
      }
    }
    assert.equal(fit.objective, Math.min(...fit.runs.map((run) => run.objective)));
    // a start of its own is the fit from that start; the same seed draws the same starts
    const again = await problem.fit({ starts: fit.runs.map((run) => run.start) });
    assert.deepEqual(again.runs.map((run) => run.x), fit.runs.map((run) => run.x));
    // an evolution, polished by the trust region
    const evolution = await problem.fit({
      algorithm: { differentialEvolution: { seed: 2, population: 8 } },
      maxIterations: 5,
    });
    // one status of the population, the polish's a field of its own
    assert.ok(["PopulationConverged", "MaxIter"].includes(evolution.status), evolution.status);
    assert.match(evolution.polishStatus, CONVERGED_OR_GRADIENT);
    // a polish which stops at its evaluations keeps the lower cost it reached: the trace of the
    // run ends at its cost and never rises
    const stopped = await problem.fit({
      algorithm: { differentialEvolution: { seed: 2, population: 8 } },
      maxIterations: 5,
      maxEvaluations: 2,
    });
    assert.equal(stopped.polishStatus, "MaxEvaluations");
    for (const run of stopped.runs) {
      assert.equal(run.trace.at(-1), run.cost);
      for (let k = 1; k < run.trace.length; k += 1) assert.ok(run.trace[k] <= run.trace[k - 1], `${run.trace}`);
    }
    assert.throws(() => problem.starts([[1]]), /estimates 2 parameters/);
    await assert.rejects(problem.fit({ maxIteration: 3 }), /unknown options maxIteration/);
  } finally {
    problem.close();
  }
});

test("every optimizer of fit/1 fits a problem of a page", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    const best = await problem.fit();
    const camel = (name) => name.replace(/_([a-z])/g, (_, letter) => letter.toUpperCase());
    for (const [name, method] of Object.entries(FIT_METHODS)) {
      const fit = await problem.fit({ algorithm: camel(name), maxIterations: 60 });
      assert.ok(fit.evaluations > 0 && fit.simulations > 0, `${name}: ${fit.status}`);
      assert.equal(fit.jacobians > 0, method.kind !== "derivative_free" && method.kind !== "global" || name === "differential_evolution", name);
      // the demo has one minimum, which every optimizer finds
      const apart = Math.abs(fit.objective - best.objective) / Math.max(Math.abs(best.objective), 1);
      assert.ok(apart < 1e-3, `${name}: the objective ${fit.objective} != ${best.objective} (${fit.status})`);
    }
    // the options of an optimizer in camel case
    const swarm = await problem.fit({ algorithm: { particleSwarm: { seed: 4, swarmSize: 12 } }, maxIterations: 5 });
    assert.equal(swarm.iterations, 5);
    await assert.rejects(problem.fit({ algorithm: "bfgs" }), /algorithm is one of trustRegion, levenbergMarquardt/);
    await assert.rejects(problem.fit({ algorithm: "nelder_mead" }), /algorithm is one of/);
    await assert.rejects(
      problem.fit({ algorithm: { tnc: { maxCGIterations: 3 } } }),
      /the algorithm tnc has no option maxCGIterations; its options are memory, maxCgIterations/,
    );
    await assert.rejects(problem.fit({ algorithm: { lbfgsb: {}, tnc: {} } }), /algorithm is one of/);
    // a setting an optimizer would ignore is refused by its name
    await assert.rejects(problem.fit({ algorithm: "bobyqa", stepTolerance: 1e-6 }), /step_tolerance, which the optimizer bobyqa would ignore/);
    // and refused when the fit opens, before any simulation, as the command line refuses it
    const simulate = problem.engine.simulate.bind(problem.engine);
    let simulated = 0;
    problem.engine.simulate = (requests) => {
      simulated += requests.length;
      return simulate(requests);
    };
    await assert.rejects(problem.fit({ algorithm: "cmaEs", gradientTolerance: 1e-6 }), (error) => {
      assert.match(error.message, /gradient_tolerance, which the optimizer cma_es would ignore/);
      assert.doesNotMatch(error.message, /petab_fit_tell/);
      return true;
    });
    assert.equal(simulated, 0);
    problem.engine.simulate = simulate;
  } finally {
    problem.close();
  }
});

test("a start whose engine fails is a failed run, and the fit fails when every start does", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  const simulate = problem.engine.simulate.bind(problem.engine);
  let calls = 0;
  let failing = (call) => call === 3;
  problem.engine.simulate = async (planned, signal) => {
    calls += 1;
    const call = calls;
    const results = await simulate(planned, signal);
    return failing(call) ? results.map(() => ({ error: "the engine broke", kind: "engine" })) : results;
  };
  try {
    const fit = await problem.fit({ starts: 2, seed: 1 });
    const failed = fit.runs.filter((run) => run.status === "Failed");
    assert.equal(failed.length, 1);
    assert.match(failed[0].error, /the engine broke/);
    assert.equal(failed[0].objective, Infinity);
    assert.deepEqual(failed[0].trace, new Float64Array());
    const other = fit.runs.find((run) => run.status !== "Failed");
    assert.equal(other.error, null);
    assert.equal(fit.objective, other.objective);
    failing = () => true;
    await assert.rejects(problem.fit({ starts: 2, seed: 1 }), /the engine broke/);
  } finally {
    problem.close();
  }
});

test("a fit which is aborted answers with the point it reached", async () => {
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    const full = await problem.fit();
    const controller = new AbortController();
    const fit = await problem.fit({
      signal: controller.signal,
      onStep: ({ step }) => {
        if (step === 3) controller.abort();
      },
    });
    assert.equal(fit.status, "UserRequested");
    assert.ok(fit.iterations < full.iterations, `${fit.iterations} ${full.iterations}`);
    assert.equal(fit.trace.length, fit.iterations + 1);
    assert.deepEqual(fit.trace, full.trace.subarray(0, fit.trace.length));
    const stopped = await problem.fit({ maxSeconds: 0 });
    assert.equal(stopped.status, "UserRequested");
  } finally {
    problem.close();
  }
});

/** The directory of the cases of the PEtab test suite, or null. */
function suite() {
  if (process.env.SBMLSIM_PETAB_SUITE_PATH) return process.env.SBMLSIM_PETAB_SUITE_PATH;
  const cache = process.env.XDG_CACHE_HOME ?? path.join(homedir(), ".cache");
  const dir = path.join(cache, "sbmlsim", "petab-test-suite", SUITE_COMMIT);
  return existsSync(path.join(dir, "v2.0.0")) ? dir : null;
}

test("the cases of the PEtab test suite are fitted in a page as on the command line", async (t) => {
  const dir = suite();
  if (dir === null || !cliHasPetab()) {
    if (process.env.SBMLSIM_CORE_REQUIRE_CASES) throw new Error("the PEtab cases or the command petab are missing");
    t.skip("the PEtab test suite is not downloaded or the command line has no command petab");
    return;
  }
  const runtime = await loaderRuntime();
  let fitted = 0;
  const record = {};
  for (const group of ["v2.0.0/sbml", "v1.0.0-converted/sbml"]) {
    const groupDir = path.join(dir, group);
    if (!existsSync(groupDir)) continue;
    for (const id of readdirSync(groupDir).filter((name) => /^\d+$/.test(name)).sort()) {
      const directory = path.join(groupDir, id);
      const yaml = path.join(directory, `_${id}.yaml`);
      if (!existsSync(yaml)) continue;
      let expected;
      try {
        expected = cliFit(yaml);
      } catch {
        // a problem the command line does not read or whose fit the engine does not carry
        continue;
      }
      const problem = await openPetab({ compiler: await compiler(), runtime, files: filesOf(directory), yaml: `_${id}.yaml` });
      try {
        await assertCliFit(problem, await problem.fit(), expected, `${group}/${id}`, record);
        fitted += 1;
      } finally {
        problem.close();
      }
    }
  }
  t.diagnostic(
    `${fitted} cases fitted as on the command line, ${record.exact} of them to the bit, ` +
      `${record.valleys ?? 0} at another point of a valley; the largest relative difference of an ` +
      `objective ${record.objective}`,
  );
  // the cases of the pinned commit whose fit the command line carries (29 of them), so a case
  // which stops being fitted fails the test
  assert.ok(fitted >= 29, `${fitted}`);
});

test("a fit lets the tasks of its host through, so one in a worker can be stopped", async () => {
  // `scheduler.yield()` resumes its continuation before the other tasks of the queue, which a
  // fit on the thread of a page wants: the click which stops it is handled first. A fit in a
  // worker is told to stop by a `message`, which is one of those other tasks, so a fit which
  // only ever yields that way starves the very message that stops it and runs to its end.
  const previous = Object.getOwnPropertyDescriptor(globalThis, "scheduler");
  // the scheduler of a browser which prioritizes its continuation, as Chrome 129 and later do
  Object.defineProperty(globalThis, "scheduler", {
    value: { yield: () => Promise.resolve() },
    configurable: true,
    writable: true,
  });
  const problem = await openPetab({ compiler: await compiler(), runtime: await loaderRuntime(), files: filesOf(DEMO) });
  try {
    // a task of the host queued before the fit, as the message which stops a fit in a worker
    // is: it runs while the fit runs, or the host is starved. The fit is long enough to pass
    // the window in which a yield of this thread stays a continuation.
    let ran = false;
    setTimeout(() => {
      ran = true;
    }, 0);
    const fit = await problem.fit({ starts: 40, seed: 3 });
    assert.equal(fit.runs.length, 40);
    assert.ok(ran, "no task of the host ran while the fit was running");
  } finally {
    problem.close();
    if (previous) Object.defineProperty(globalThis, "scheduler", previous);
    else delete globalThis.scheduler;
  }
});
