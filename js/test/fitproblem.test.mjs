// The planner of the fits of sbmlsim in the JavaScript host (`fitproblem.mjs`): the requests
// `fit/1` of the documents `fitproblem/1` of the fit fixtures (`testdata/fit`) are the ones of
// sbmlsim 0.57 by the bits of their numbers, a case with gaps throws its gaps, and the compiled
// model of a fit simulates the residuals of python, within the agreement of the engine of a page
// with the native one.

import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import * as fitModule from "../fit.mjs";
import * as fitproblemModule from "../fitproblem.mjs";
import {
  FITPROBLEM_CONTRACT,
  FitProblemError,
  build,
  compileFitModel,
  fitRequest as fit,
  plans,
} from "../fitproblem.mjs";
import { ROOT, compilerWasm, convergedDocument, integrationError, loaderRuntime } from "./helpers.mjs";

const TESTDATA = path.join(ROOT, "testdata", "fit");
// what becomes of every gap of sbmlsim 0.57, which the tests of the crate and of python read
const FATES = JSON.parse(
  readFileSync(path.join(ROOT, "js", "test", "fixtures", "fitproblem_fates.json"), "utf8"),
);
/** The cases of the large model of HCTZ, which the tests of Rust and python cover. */
const LARGE = new Set(["hctz_pk", "hctz_iv", "gap_loss_function", "gap_residual"]);
const CASES = readdirSync(TESTDATA)
  .filter((name) => name.endsWith(".json"))
  .map((name) => name.slice(0, -5))
  .filter((name) => !LARGE.has(name))
  .sort();

let compilerPromise = null;
function compiler() {
  compilerPromise ??= createCompiler({ compiler: compilerWasm() });
  return compilerPromise;
}

function record(name) {
  return JSON.parse(readFileSync(path.join(TESTDATA, `${name}.json`), "utf8"));
}

function models(fixture) {
  return Object.fromEntries(
    Object.entries(fixture.models).map(([id, model]) => [
      id,
      readFileSync(path.join(TESTDATA, "models", model.file), "utf8"),
    ]),
  );
}

/** A number of a record: `null` and `"NaN"` are `NaN`, `"inf"` and `"-inf"` the infinities. */
function number(value) {
  if (value === null || value === "NaN") return NaN;
  if (value === "inf") return Infinity;
  if (value === "-inf") return -Infinity;
  return typeof value === "number" ? value : undefined;
}

/** Where the answer differs from the record, every number by its bits; a key of the answer the
 * record does not write is a default of the contract. */
function differences(got, want, at, found) {
  if (want !== null && typeof want === "object" && !Array.isArray(want)) {
    for (const [key, value] of Object.entries(want)) {
      if (!(key in got)) {
        if (value !== null) found.push(`${at}.${key}: missing`);
        continue;
      }
      differences(got[key], value, `${at}.${key}`, found);
    }
    return found;
  }
  if (Array.isArray(want)) {
    if (!Array.isArray(got) || got.length !== want.length) {
      found.push(`${at}: other length`);
      return found;
    }
    want.forEach((value, k) => differences(got[k], value, `${at}[${k}]`, found));
    return found;
  }
  const [a, b] = [number(got), number(want)];
  if (a !== undefined && b !== undefined) {
    // the synthetic timecourse of a PK batch, which the engine replaces: differences of the
    // exponentials of libm, which differ from numpy's by a unit in the last place
    const probe = at.includes(".batch.values[") && Number.isFinite(a) && Number.isFinite(b);
    if (probe ? !withinUlps(a, b, 8) : !Object.is(a, b)) found.push(`${at}: ${got} != ${want}`);
    return found;
  }
  if (got !== want) found.push(`${at}: ${got} != ${want}`);
  return found;
}

test("the contract", () => {
  assert.equal(FITPROBLEM_CONTRACT, "fitproblem/1.2");
});

for (const name of CASES) {
  test(`fixture ${name}`, async () => {
    const fixture = record(name);
    const problem = fixture.problem;
    const options = { compiler: await compiler() };
    if (problem.request === null) {
      // a gap of sbmlsim 0.57 by its fate (`fixtures/fitproblem_fates.json`): closed, whose
      // residuals the tests of the crate compare, or refused by the codes of its gaps in the
      // words of sbmlsim
      if (FATES.closed.includes(name)) {
        build(problem.problem, models(fixture), options);
        return;
      }
      const codes = FATES.refused[name];
      assert.ok(codes, `the case ${name} has no fate`);
      const recorded = problem.gaps.map((g) => JSON.stringify([g.code, g.message]));
      assert.throws(
        () => build(problem.problem, models(fixture), options),
        (error) => {
          assert.ok(error instanceof FitProblemError);
          assert.equal(error.kind, "gap");
          assert.ok(error.gaps.length > 0);
          for (const gap of error.gaps) {
            assert.ok(recorded.includes(JSON.stringify(gap)));
            assert.ok(codes.includes(gap[0]));
          }
          return true;
        },
      );
      return;
    }
    const built = build(problem.problem, models(fixture), options);
    assert.deepEqual(differences(built.cost.request, problem.request, "request", []), []);
    assert.deepEqual(built.cost.rows, problem.residual_rows);
    assert.equal(built.evaluation_error, null);
    for (const [id, recorded] of Object.entries(problem.fit_models)) {
      const model = built.cost.models[id];
      assert.deepEqual(model.rules, Object.keys(recorded.rules));
      assert.deepEqual(model.observables, Object.keys(recorded.observables));
    }
  });
}

/** Whether two finite doubles are within `n` units in the last place. */
function withinUlps(a, b, n) {
  const larger = Math.max(Math.abs(a), Math.abs(b));
  if (larger === 0) return true;
  const ulp = 2 ** (Math.floor(Math.log2(larger)) - 52);
  return Math.abs(a - b) <= n * ulp;
}

/**
 * Whether a residual of `engine.wasm` is the one python computed with the native engine: the
 * engine of a page is not the native one bitwise (`crates/host/src/native.rs`), so the
 * simulated value within `1e-9` of the measurement, relative, and `error`, the error of the
 * integration of the residuals (`integrationError`) by which the engine's steps differ from the
 * record's.
 */
function close(residual, expected, measurement, noise, error = 0) {
  if (!Number.isFinite(residual) || !Number.isFinite(expected)) return Object.is(residual, expected);
  return Math.abs(residual - expected) <= (1e-9 * Math.max(Math.abs(measurement), 1e-300)) / noise + error;
}

/**
 * The residuals the compiled model of the fit of a document simulates, in the order of the rows
 * of its cost, with the measurement and the noise of each.
 */
async function simulatedResiduals(document, given, options) {
  const built = build(document, given, options);
  const fitModel = compileFitModel(document, given, options);
  const runtime = await loaderRuntime();
  const instance = await runtime.instantiate(fitModel.wasm, fitModel.description);
  const conditions = new Map(built.cost.request.conditions.map((c) => [c.id, c.request]));
  const residuals = [];
  for (const curve of built.cost.request.curves) {
    const { columns, nRows, values } = instance.simulate(conditions.get(curve.condition));
    const width = columns.length;
    const time = columns.indexOf("time");
    const column = columns.indexOf(curve.column);
    curve.times.forEach((t, k) => {
      const rows = [...Array(nRows).keys()].filter((r) => values[r * width + time] === t);
      const at = curve.after_change?.[k] ? rows[rows.length - 1] : rows[0];
      residuals.push({
        id: `${curve.id}[${k}]`,
        residual: (values[at * width + column] - curve.values[k]) / curve.noise[k],
        measurement: curve.values[k],
        noise: curve.noise[k],
      });
    });
  }
  return { built, residuals };
}

for (const name of ["toy_decay", "observables_pointwise"]) {
  test(`the model of the fit of ${name} simulates the residuals of python`, async () => {
    const fixture = record(name);
    const problem = fixture.problem;
    const options = { compiler: await compiler() };
    const given = models(fixture);
    const { built, residuals } = await simulatedResiduals(problem.problem, given, options);
    const converged = (await simulatedResiduals(convergedDocument(problem.problem), given, options)).residuals;
    const error = integrationError(
      residuals.map((r) => r.residual),
      converged.map((r) => r.residual),
    );
    const want = problem.points[0].residuals;
    assert.equal(residuals.length, built.cost.rows.length);
    residuals.forEach(({ id, residual, measurement, noise }, row) => {
      const expected = want[built.cost.rows[row]];
      assert.ok(close(residual, expected, measurement, noise, error), `${id}: ${residual} != ${expected}`);
    });
  });
}

test("the log observable of a Formula observable is the logarithm of its simulated values", async () => {
  // the log-normal noise of the mappings of `Formula` observables of their experiment, which
  // are no symbols of the model (#410), against the normal noise of the same document
  const fixture = record("observables_pointwise");
  const given = models(fixture);
  const options = { compiler: await compiler() };
  const runtime = await loaderRuntime();
  const columns = async (distribution) => {
    const document = structuredClone(fixture.problem.problem);
    document.settings.objective = "likelihood";
    for (const mapping of document.mappings) {
      mapping.noise.formula = "0.1";
      mapping.noise.distribution = distribution;
    }
    const built = build(document, given, options);
    const fitModel = compileFitModel(document, given, options);
    const instance = await runtime.instantiate(fitModel.wasm, fitModel.description);
    const conditions = new Map(built.cost.request.conditions.map((c) => [c.id, c.request]));
    return built.cost.request.curves.map((curve) => {
      const { columns: names, nRows, values } = instance.simulate(conditions.get(curve.condition));
      const width = names.length;
      const time = names.indexOf("time");
      const column = names.indexOf(curve.column);
      assert.notEqual(column, -1, `${curve.id}: ${curve.column}`);
      const simulated = curve.times.map((t) => {
        const at = [...Array(nRows).keys()].find((r) => values[r * width + time] === t);
        return values[at * width + column];
      });
      return { curve, simulated };
    });
  };
  const normal = await columns("normal");
  const log = await columns("log-normal");
  assert.equal(log.length, 3);
  log.forEach(({ curve, simulated }, c) => {
    assert.equal(curve.id, normal[c].curve.id);
    curve.times.forEach((_, k) => {
      const want = Math.log(normal[c].simulated[k]);
      assert.ok(
        Math.abs(simulated[k] - want) <= 1e-9 * Math.abs(want),
        `${curve.id}[${k}]: ${simulated[k]} != ${want}`,
      );
      const data = Math.log(normal[c].curve.values[k]);
      assert.ok(Math.abs(curve.values[k] - data) <= 1e-15 * Math.abs(data), `${curve.id}[${k}]`);
    });
  });
});

test("the plans are the ones of sbmlsim", async () => {
  const fixture = record("urine_shifted");
  const got = plans(fixture.problem.problem, models(fixture), { compiler: await compiler() });
  assert.deepEqual(differences(got, fixture.problem.plans, "plans", []), []);
});

test("a document of another contract is refused", async () => {
  const fixture = record("toy_decay");
  const document = { ...fixture.problem.problem, contract: "fitproblem/2" };
  assert.throws(
    () => build(document, models(fixture), { compiler: null }),
    /does not export fitproblem_build/,
  );
  const options = { compiler: await compiler() };
  assert.throws(
    () => build(document, models(fixture), options),
    (error) => error instanceof FitProblemError && error.kind === "document",
  );
  assert.throws(() => build(fixture.problem.problem, { model: 3 }, options), TypeError);
});

test("every name of python is an export of the module or has the reason it is none", () => {
  const { names, absent, javascript, constants } = JSON.parse(
    readFileSync(path.join(ROOT, "js", "test", "fixtures", "fitproblem_names.json"), "utf8"),
  );
  const exported = [
    ...Object.values(names).filter((name) => name !== null),
    ...Object.keys(javascript),
    ...Object.values(constants).map((constant) => constant.javascript),
  ];
  for (const constant of Object.values(constants)) {
    assert.deepEqual(fitproblemModule[constant.javascript], constant.value, constant.javascript);
  }
  const modules = [...Object.keys(fitproblemModule), ...Object.keys(fitModule)];
  assert.deepEqual([...new Set(modules)].sort(), [...exported].sort());
  const none = Object.keys(names).filter((name) => names[name] === null);
  assert.deepEqual(Object.keys(absent).sort(), none.sort());
});

test("a bound which is not finite and a loss are carried by the request", async () => {
  const options = { compiler: await compiler() };
  const bounds = record("gap_parameter_bounds");
  const built = build(bounds.problem.problem, models(bounds), options);
  assert.equal(built.cost.request.parameters[0].upper, "inf");
  const loss = record("gap_loss_function");
  assert.equal(build(loss.problem.problem, models(loss), options).cost.request.loss, "soft_l1");
});

test("a fit of a document from the starts of a seed is the one of scipy", async () => {
  // the starts of the seed are the ones sbmlsim drew, bit for bit, and the fit of the page from
  // them, the trust region of scipy in compiler.wasm, finds the optimum of scipy within the
  // tolerances it ran with
  const fixture = record("toy_decay");
  const recorded = fixture.fits[0];
  const given = models(fixture);
  const options = { compiler: await compiler() };
  const arguments_ = recorded.runs[0].arguments;
  const built = build(fixture.problem.problem, given, {
    ...options,
    fit: { seed: recorded.seed, size: recorded.runs.length, arguments: arguments_ },
  });
  const request = built.cost.request;
  assert.deepEqual(
    request.starts,
    recorded.runs.map((run) => run.start),
  );
  assert.equal(request.optimizer.diff_step, arguments_.diff_step);
  const fitModel = compileFitModel(fixture.problem.problem, given, options);
  const runtime = await loaderRuntime();
  const instance = await runtime.instantiate(fitModel.wasm, fitModel.description);
  const simulate = async (simulations) => simulations.map(({ request: r }) => instance.simulate(r));
  const done = await fit(request, { ...options, simulate });
  assert.equal(done.runs.length, recorded.runs.length);
  recorded.runs.forEach((run, k) => {
    const got = done.runs[k];
    assert.ok(Math.abs(got.cost - run.cost) <= arguments_.ftol * run.cost, `run ${k}: ${got.cost}`);
    assert.ok(Math.abs(got.values[0] - run.x[0]) <= arguments_.xtol * run.x[0], `run ${k}: ${got.values}`);
    assert.deepEqual(got.start, run.start);
  });
  assert.equal(done.cost, Math.min(...done.runs.map((run) => run.cost)));
  // an argument of scipy the engine does not run is refused by its name
  assert.throws(
    () => build(fixture.problem.problem, given, { ...options, fit: { seed: 1, arguments: { method: "lm" } } }),
    (error) => error instanceof FitProblemError && /'method'/.test(error.message),
  );
});

test("a start which does not integrate is a point the fit of a page does not take", async () => {
  // the page tells a failed integration at the start values of the fit: the fit is resolved
  // against the tables of its evaluations, and its runs are the runs of a fit whose start
  // integrates (`a_start_which_does_not_integrate_is_a_point_the_fit_does_not_take` of
  // `crates/fit/tests/asking.rs` holds the same natively)
  const fixture = record("toy_decay");
  const given = models(fixture);
  const options = { compiler: await compiler() };
  const built = build(fixture.problem.problem, given, { ...options, fit: { seed: 1, size: 2 } });
  const fitModel = compileFitModel(fixture.problem.problem, given, options);
  const runtime = await loaderRuntime();
  const instance = await runtime.instantiate(fitModel.wasm, fitModel.description);
  const simulate = async (simulations) => simulations.map(({ request: r }) => instance.simulate(r));
  let opening = true;
  const failingStart = async (simulations) => {
    if (!opening) return simulate(simulations);
    opening = false;
    return simulations.map(() => ({ error: "the start of the test does not integrate", kind: "integration" }));
  };
  const failed = await fit(built.cost.request, { ...options, simulate: failingStart });
  const plain = await fit(built.cost.request, { ...options, simulate });
  const timeless = (run) => ({ ...run, seconds: 0 });
  assert.equal(opening, false);
  assert.deepEqual(failed.runs.map(timeless), plain.runs.map(timeless));
  assert.equal(failed.cost, plain.cost);
  assert.ok(Number.isFinite(failed.cost));
});

/** sbmlsim's `tests.fit.test_scalar_mappings:peak_below_20_litre`, the `Custom` `peak`. */
function peakBelow20Litre(time, values) {
  if (values.V[0] > 20) throw new Error("ValueError: the volume is too large");
  let peak = -Infinity;
  for (const value of values["[C]"]) peak = Number.isNaN(peak) || Number.isNaN(value) ? NaN : Math.max(peak, value);
  return peak;
}

/** The host of the observables of the fixtures: every observable at every point. */
function observeFixtures(question) {
  const functions = { peak: peakBelow20Litre };
  const values = {};
  const errors = [];
  for (const id of question.observables) {
    values[id] = question.points.map((point) => {
      try {
        return functions[id](point.time, point.columns);
      } catch (error) {
        errors.push({ observable: id, index: point.index, message: error.message });
        return NaN;
      }
    });
  }
  return { values, errors };
}

test("a run whose host throws fails alone in the fit of a page, as natively", async () => {
  // the function of the observables of the page throws at the first question of the first run:
  // that run fails with the error as its message and its start as given (3.2 of a logarithmic
  // scale does not come back from its logarithm), the other runs are the runs of a fit of their
  // starts alone, a fit whose every run fails answers with its first run, and a host which
  // throws while the fit opens, before any run, fails the fit
  // (`a_run_whose_host_fails_fails_alone_ask_tell_and_on_the_batch_alike` of
  // `crates/fitproblem/tests/gaps.rs` holds the same against the native fit, bit for bit)
  const fixture = record("gap_observable_custom");
  const given = models(fixture);
  const options = { compiler: await compiler() };
  for (const scale of ["lin", "log10"]) {
    const document = structuredClone(fixture.problem.problem);
    document.parameters[0].scale = scale;
    const built = build(document, given, options);
    const fitModel = compileFitModel(document, given, options);
    const runtime = await loaderRuntime();
    const instance = await runtime.instantiate(fitModel.wasm, fitModel.description);
    const simulate = async (simulations) =>
      simulations.map(({ request }) => {
        try {
          return instance.simulate(request);
        } catch (error) {
          return { error: error.message, kind: error.kind };
        }
      });
    const request = (starts) => ({
      ...built.cost.request,
      starts,
      optimizer: { ...(built.cost.request.optimizer ?? {}), max_iterations: 3 },
    });
    const failingOnce = () => {
      let armed = true;
      return async (question) => {
        if (armed) {
          armed = false;
          throw new RangeError("the function of the test threw");
        }
        return observeFixtures(question);
      };
    };
    const done = await fit(request([[3.2], [10], [15]]), { ...options, simulate, observe: failingOnce() });
    assert.equal(done.runs.length, 3);
    const [failed, ...others] = done.runs;
    assert.equal(failed.status, "Failed");
    assert.match(failed.message, /the host failed: RangeError: the function of the test threw/);
    assert.deepEqual(failed.start, [3.2]);
    assert.deepEqual(failed.values, [3.2]);
    assert.equal(failed.cost, Infinity);
    assert.ok(others.every((run) => run.message === undefined && run.status !== "Failed"));
    const alone = await fit(request([[10], [15]]), { ...options, simulate, observe: observeFixtures });
    const timeless = (run) => ({ ...run, seconds: 0 });
    assert.deepEqual(others.map(timeless), alone.runs.map(timeless));
    assert.equal(done.cost, alone.cost);
    // every run fails: the first start as given
    const throwing = async () => {
      throw new Error("always");
    };
    const none = await fit(request([[3.2], [10]]), { ...options, simulate, observe: throwing });
    assert.equal(none.status, "Failed");
    assert.equal(none.cost, Infinity);
    assert.deepEqual(none.x, [3.2]);
    assert.ok(none.runs.every((run) => run.status === "Failed" && /always/.test(run.message)));
    // the fit of the document of such runs with analyses of its optimum answers its runs, with the
    // refusal of the analyses in place of them, and does not throw them away
    const analysed = await fitModule.fit(document, given, {
      ...options,
      simulate: (simulations) => simulate(simulations),
      observe: throwing,
      seed: 3,
      size: 2,
      arguments: { max_nfev: 3 },
      identifiability: { fisher: {} },
    });
    assert.equal(analysed.status, fitproblemModule.FIT_FAILED_RUN);
    assert.equal(analysed.runs.length, 2);
    assert.ok(analysed.runs.every((run) => run.status === fitproblemModule.FIT_FAILED_RUN));
    assert.equal(analysed.identifiability, null);
    assert.match(analysed.identifiability_error, /every run of the fit failed, .*always/);
    // a host which throws while the fit opens fails the fit, with its error
    const brokenOpening = async () => {
      throw new TypeError("the simulation of the page threw");
    };
    await assert.rejects(
      fit(request([[3.2]]), { ...options, simulate: brokenOpening, observe: observeFixtures }),
      (error) =>
        error instanceof FitProblemError &&
        /the host failed: TypeError: the simulation of the page threw/.test(error.message),
    );
  }
});

test("a fit of a Custom observable asks the page for its values", async () => {
  // the fit of a page, ask/tell: the page simulates the conditions and then answers the
  // observables of the host of those simulations; at the points of the record the residuals of
  // the fit are the ones of python
  const fixture = record("gap_observable_custom");
  const problem = fixture.problem;
  const given = models(fixture);
  const options = { compiler: await compiler() };
  const built = build(problem.problem, given, options);
  assert.equal(built.cost.request.curves[0].reduction.kind, "host");
  const fitModel = compileFitModel(problem.problem, given, options);
  const runtime = await loaderRuntime();
  const instance = await runtime.instantiate(fitModel.wasm, fitModel.description);
  const simulate = async (simulations) =>
    simulations.map(({ request }) => {
      try {
        return instance.simulate(request);
      } catch (error) {
        return { error: error.message, kind: error.kind };
      }
    });
  // the same fit at the tolerances of `convergedDocument`, against which the error of the
  // integration is measured
  const tight = build(convergedDocument(problem.problem), given, options);
  for (const point of problem.points) {
    const at = (cost) => {
      const request = structuredClone(cost.request);
      request.parameters[0].start = point.x[0];
      request.optimizer = { ...(request.optimizer ?? {}), max_iterations: 0 };
      return request;
    };
    let asked = 0;
    const observe = async (question) => {
      asked += 1;
      assert.deepEqual(question.observables, ["peak"]);
      return observeFixtures(question);
    };
    const done = await fit(at(built.cost), { ...options, simulate, observe });
    assert.ok(asked > 0);
    assert.deepEqual(done.x, point.x);
    const converged = await fit(at(tight.cost), { ...options, simulate, observe: observeFixtures });
    const error = integrationError(done.residuals, converged.residuals);
    const want = point.residuals[built.cost.rows[0]];
    assert.ok(
      close(done.residuals[0], want, problem.problem.mappings[0].data.y[0], 1, error),
      `${done.residuals[0]} != ${want}`,
    );
  }
  // a fit of a loss and of several starts runs every start, and gives the best of them
  const several = { ...built.cost.request, loss: "cauchy", starts: [[10], problem.points[1].x] };
  several.optimizer = { ...(several.optimizer ?? {}), max_iterations: 2 };
  const runs = await fit(several, { ...options, simulate, observe: observeFixtures });
  assert.equal(runs.runs.length, 2);
  assert.equal(runs.cost, Math.min(...runs.runs.map((run) => run.cost)));
  // what the fit of a page does not run is refused, not dropped: an identifiability
  const identifiability = { ...built.cost.request, identifiability: { fisher: true } };
  await assert.rejects(
    fit(identifiability, { ...options, simulate, observe: observeFixtures }),
    (error) =>
      error instanceof FitProblemError && error.kind === "fit" && /identifiability of the engine/.test(error.message),
  );
  // a fit of observables of the host without an observe function is refused
  await assert.rejects(
    fit(built.cost.request, { ...options, simulate }),
    (error) => error instanceof FitProblemError && /observe function/.test(error.message),
  );
});

test("the seed of a build is an integer of 64 bits, a bigint past 2^53", async () => {
  const name = CASES.find((n) => record(n).problem.request !== null);
  const fixture = record(name);
  const options = { compiler: await compiler() };
  build(fixture.problem.problem, models(fixture), { ...options, seed: 2n ** 64n - 1n });
  build(fixture.problem.problem, models(fixture), { ...options, seed: 0 });
  for (const seed of [2 ** 60, -1, 0.5, 2n ** 64n, "1"]) {
    assert.throws(() => build(fixture.problem.problem, models(fixture), { ...options, seed }), RangeError, `${seed}`);
  }
});
