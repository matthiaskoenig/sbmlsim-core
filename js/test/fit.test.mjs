// The fit of a document and its analyses in the JavaScript host (`fit.mjs`): the analyses of the
// fixture `toy_decay` at its recorded parameter set are the ones of sbmlsim 0.57 (the metrics
// within `1e-9` of their field, the Fisher information of the sensitivities of a page within
// `1e-3` of the recorded one, the profile within `1e-3`), a fit of a document analyses its best
// run, what the analyses refuse is refused before the first simulation, and the samples of the
// posterior of a document are sampled batch by batch, the sampler `nuts` on the sensitivities.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { analyses, fisher, fit, metrics, predictiveCheck, sample } from "../fit.mjs";
import { FITPROBLEM_CONTRACT, FitProblemError, build, compileFitModel } from "../fitproblem.mjs";
import { ROOT, compilerWasm, convergedDocument, integrationError, loaderRuntime } from "./helpers.mjs";

const TESTDATA = path.join(ROOT, "testdata", "fit");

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

/** A number of an answer or a record: `null` is `NaN`, the strings the infinities. */
function number(value) {
  if (value === null || value === "NaN") return NaN;
  if (value === "inf") return Infinity;
  if (value === "-inf") return -Infinity;
  return typeof value === "number" ? value : undefined;
}

/** The numbers of a number or of nested arrays of them, `undefined` of anything else. */
function leaves(value) {
  if (Array.isArray(value)) {
    const out = [];
    for (const item of value) {
      const inner = leaves(item);
      if (inner === undefined) return undefined;
      out.push(...inner);
    }
    return out;
  }
  const n = number(value);
  return n === undefined ? undefined : [n];
}

/**
 * Where an answer differs from a record by the rule of the analyses of the record: every number
 * within `rtol` of the largest magnitude of its field and, given `converged`, the answer at the
 * tolerances of `convergedDocument`, within the error of the integration of its field
 * (`integrationError`).
 */
function differences(got, want, at, rtol, found = [], converged = undefined) {
  const g = leaves(got);
  const w = leaves(want);
  if (g !== undefined && w !== undefined) {
    if (g.length !== w.length) return found.push(`${at}: lengths`), found;
    const c = converged === undefined ? undefined : leaves(converged);
    const error = c === undefined || c.length !== g.length ? 0 : integrationError(g, c);
    const scale = Math.max(0, ...w.filter(Number.isFinite).map(Math.abs));
    g.forEach((a, k) => {
      const b = w[k];
      const same =
        (Number.isNaN(a) && Number.isNaN(b)) || a === b || Math.abs(a - b) <= rtol * scale + error;
      if (!same) found.push(`${at}[${k}]: ${a} != ${b}`);
    });
    return found;
  }
  if (want !== null && typeof want === "object" && !Array.isArray(want)) {
    if (Array.isArray(want.rows) && Array.isArray(want.columns)) {
      assert.deepEqual(got.columns, want.columns, at);
      want.columns.forEach((name, c) =>
        differences(
          got.rows.map((r) => r[c]),
          want.rows.map((r) => r[c]),
          `${at}.${name}`,
          rtol,
          found,
          converged?.rows.map((r) => r[c]),
        ),
      );
      return found;
    }
    for (const [key, value] of Object.entries(want)) {
      differences(got[key], value, `${at}.${key}`, rtol, found, converged?.[key]);
    }
    return found;
  }
  if (Array.isArray(want)) {
    const tight = Array.isArray(converged) && converged.length === want.length ? converged : undefined;
    want.forEach((value, k) => differences(got[k], value, `${at}[${k}]`, rtol, found, tight?.[k]));
    return found;
  }
  if (got !== want) found.push(`${at}: ${got} != ${want}`);
  return found;
}

/** The host of a document: the compiled models of the fit of its two requests. */
async function host(fixture, given, options) {
  const runtime = await loaderRuntime();
  const instances = {};
  for (const request of ["cost", "evaluation"]) {
    const model = compileFitModel(fixture.problem.problem, given, { ...options, request });
    instances[request] = await runtime.instantiate(model.wasm, model.description);
  }
  let simulations = 0;
  const simulate = async (asked, of) => {
    simulations += asked.length;
    return asked.map(({ request }) => instances[of].simulate(request));
  };
  return { simulate, simulations: () => simulations };
}

test("the analyses of a page are the ones of sbmlsim", async () => {
  const fixture = record("toy_decay");
  const document = fixture.problem.problem;
  const given = models(fixture);
  const options = { compiler: await compiler() };
  const { simulate } = await host(fixture, given, options);
  const recorded = fixture.analyses;
  const values = recorded.parameter_set;
  const answer = await analyses(
    document,
    given,
    {
      parameter_set: { sid: "recorded", values },
      fisher: {},
      metrics: true,
      profile: { settings: recorded.profile.settings, pids: ["k"] },
    },
    { ...options, simulate },
  );
  // the jacobian of the Fisher information is the forward sensitivities of the tables the
  // analyses ask for, as the one of the engine of python
  assert.equal(answer.fisher.jacobian_of, "sensitivities");
  // and the central differences of the step `cbrt(rtol)`, `1e-2` of the tolerance `1e-6`, where
  // they are asked for, whose error is the noise of the integrator over the step, about `1e-4`
  // of an entry of the jacobian
  const differenced = await fisher(document, given, values, {
    ...options,
    simulate,
    sid: "recorded",
    jacobian: "central_differences",
  });
  assert.equal(differenced.jacobian_of, "central_differences");
  assert.deepEqual(differences(differenced.matrix, recorded.fisher.matrix, "differenced", 1e-3), []);
  const found = [
    ...differences(answer.fisher.matrix, recorded.fisher.matrix, "fisher.matrix", 1e-3),
    ...differences(answer.metrics, recorded.metrics, "metrics", 1e-9),
    ...differences(answer.profile.profiles, recorded.profile.result.profiles, "profiles", 1e-3),
  ];
  assert.deepEqual(found, []);
  // one analysis of its own is the one of the request
  const alone = await fisher(document, given, values, { ...options, simulate, sid: "recorded" });
  assert.deepEqual(alone, answer.fisher);
  assert.deepEqual(await metrics(document, given, values, { ...options, simulate, sid: "recorded" }), answer.metrics);
});

test("the predictive check of a page is the one of sbmlsim", async () => {
  const checks = JSON.parse(
    readFileSync(path.join(TESTDATA, "analyses", "predictive_check.json"), "utf8"),
  ).checks.filter((check) => ["toy_decay", "likelihood_gsd"].includes(check.case));
  const options = { compiler: await compiler() };
  for (const check of checks) {
    const fixture = record(check.case);
    const given = models(fixture);
    const { simulate } = await host(fixture, given, options);
    const [got, converged] = await Promise.all(
      [fixture.problem.problem, convergedDocument(fixture.problem.problem)].map((document) =>
        predictiveCheck(document, given, check.parameters, check.variability, {
          ...options,
          simulate,
          ...check.options,
        }),
      ),
    );
    assert.deepEqual(differences(got, check.result, check.name, 1e-9, [], converged), []);
  }
});

test("a fit of a document analyses its best run, and what the analyses refuse is refused first", async () => {
  const fixture = record("toy_decay");
  const document = fixture.problem.problem;
  const given = models(fixture);
  const options = { compiler: await compiler() };
  const { simulate, simulations } = await host(fixture, given, options);
  const done = await fit(document, given, {
    ...options,
    simulate,
    seed: 5,
    size: 2,
    identifiability: { fisher: {}, metrics: true },
  });
  assert.equal(done.runs.length, 2);
  assert.equal(done.identifiability.fisher.sid, "fit");
  assert.deepEqual(done.identifiability.fisher.values, done.x);
  assert.deepEqual(Object.keys(done.identifiability).sort(), ["fisher", "metrics"]);
  // a profile of no parameter of the problem
  const before = simulations();
  await assert.rejects(
    fit(document, given, { ...options, simulate, seed: 5, size: 2, identifiability: { profile: { pids: ["V"] } } }),
    (error) => error instanceof FitProblemError && error.kind === "analysis",
  );
  assert.equal(simulations(), before);
});

test("the posterior of a document is sampled in a page, the sampler nuts on its sensitivities", async () => {
  const fixture = record("posterior_correlated");
  const document = fixture.problem.problem;
  const given = models(fixture);
  const options = { compiler: await compiler() };
  const { simulate, simulations } = await host(fixture, given, options);
  const values = fixture.analyses.parameter_set;
  const k = Object.keys(values).length;
  for (const settings of [
    { method: "ensemble", samples: 40, seed: 3 },
    { method: "nuts", samples: 40, seed: 3, nuts: { chains: 2, tune: 60 } },
  ]) {
    const progress = [];
    const answer = await sample(document, given, values, {
      ...options,
      simulate,
      sid: "recorded",
      settings,
      onProgress: (step) => progress.push(step),
    });
    assert.equal(answer.contract, "posteriorsample/1");
    assert.equal(answer.sid, "recorded");
    assert.equal(answer.iterations, 40);
    assert.equal(answer.stopped, false);
    assert.equal(answer.chains[0].x.length, 41);
    assert.equal(answer.chains[0].x[0].length, k);
    assert.equal(answer.settings.method, settings.method);
    assert.ok(answer.seconds > 0);
    assert.equal(answer.nuts !== undefined && answer.nuts !== null, settings.method === "nuts");
    if (settings.method === "nuts") {
      assert.equal(answer.nuts.tuned, 60);
      assert.equal(answer.chains.length, 2);
    }
    assert.ok(progress.length > 10);
    assert.equal(progress.at(-1).iterations, 40);
    assert.ok(progress.every((step, at) => at === 0 || step.iterations >= progress[at - 1].iterations));
    // the same request samples the same chains
    const again = await sample(document, given, values, { ...options, simulate, sid: "recorded", settings });
    assert.deepEqual(again.chains, answer.chains);
    // the analyses of a request sample alike
    const asked = await analyses(
      document,
      given,
      { parameter_set: { sid: "recorded", values }, sample: { starts: [], settings } },
      { ...options, simulate },
    );
    assert.deepEqual(asked.sample.chains, answer.chains);
  }
  // a signal and a time limit stop a sampling at its next batch, with the samples so far
  const controller = new AbortController();
  const stopped = await sample(document, given, values, {
    ...options,
    simulate,
    settings: { method: "ensemble", samples: 400, seed: 3 },
    onProgress: ({ iterations }) => {
      if (iterations >= 5) controller.abort();
    },
    signal: controller.signal,
  });
  assert.equal(stopped.stopped, true);
  assert.ok(stopped.iterations >= 5 && stopped.iterations < 400);
  const late = await sample(document, given, values, {
    ...options,
    simulate,
    settings: { method: "ensemble", samples: 400, seed: 3, max_seconds: 0 },
  });
  assert.equal(late.stopped, true);
  assert.equal(late.iterations, 0);
  // what a sampling refuses is refused before its first simulation
  const before = simulations();
  await assert.rejects(
    sample(document, given, values, { ...options, simulate, starts: [[1]], settings: { method: "ensemble" } }),
    (error) => error instanceof FitProblemError && error.kind === "analysis",
  );
  assert.equal(simulations(), before);
  await assert.rejects(sample(document, given, values, { ...options, simulate, sampler: "nuts" }), TypeError);
});

/** Standard normal draws (python's `random.Random(391).gauss`), ten per curve. */
const Z = [
  -2.5241, 0.1139, -0.9944, -1.098, 1.3532, 1.7925, 1.1381, 0.2651, 0.8983, -1.2655, 0.076, 1.0492, -0.5459, 0.458,
  0.9026, -0.7517, -0.801, 0.5291, -1.0092, -1.0179, 0.7792, -0.8429, -0.2234, -0.1226, 1.6603, -1.7298, -1.7896,
  -0.666, -0.3742, -1.1416,
];

/**
 * The document of `toy_decay` with three curves of synthetic data of the rate 0.2 and the noise
 * 0.25 of the logarithm over the SD of their rows (none, 0.05 and 0.1), a likelihood whose three
 * mappings share the estimated noise parameter `sigma_s` of `sqrt(sd^2 + sigma_s^2)`.
 */
function sharedNoise(fixture) {
  const document = structuredClone(fixture.problem.problem);
  document.contract = FITPROBLEM_CONTRACT;
  document.settings.objective = "likelihood";
  const times = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
  const template = document.mappings[0];
  document.mappings = [0, 0.05, 0.1].map((sdLog, c) => {
    const mapping = structuredClone(template);
    const sigma = Math.sqrt(sdLog * sdLog + 0.25 * 0.25);
    mapping.id = `ToyDecay.fm_decay_${c}`;
    mapping.mapping = `fm_decay_${c}`;
    mapping.data.x = times;
    mapping.data.y = times.map((t, i) => Math.exp(-0.2 * t + sigma * Z[10 * c + i]));
    mapping.weights.points = times.map(() => 1);
    mapping.noise = {
      declared: true,
      formula: "sqrt(sd^2 + sigma_s^2)",
      distribution: "log-normal",
      observable: null,
      placeholders: ["sd"],
      placeholder_values: times.map(() => [sdLog]),
      parameters: [{ id: "sigma_s", value: 1, estimate: true, lower: 1e-3, upper: 10 }],
      selections: [],
    };
    return mapping;
  });
  document.groups[0].mappings = [0, 1, 2];
  return document;
}

test("a noise parameter the document estimates is a parameter of a fit, its analyses and a predictive check", async () => {
  const fixture = record("toy_decay");
  const document = sharedNoise(fixture);
  const given = models(fixture);
  const options = { compiler: await compiler() };
  const { simulate } = await host({ problem: { problem: document } }, given, options);
  const done = await fit(document, given, {
    ...options,
    simulate,
    seed: 7,
    size: 3,
    identifiability: { fisher: {} },
  });
  // one parameter of the three mappings, after the parameters of the document
  assert.deepEqual(done.identifiability.fisher.pids, ["k", "sigma_s"]);
  const [rate, sigma] = done.x;
  assert.ok(Math.abs(rate - 0.2) < 0.02, `the rate ${rate}`);
  assert.ok(Math.abs(sigma - 0.25) < 0.25 * 0.25, `the noise ${sigma}`);
  const check = await predictiveCheck(
    document,
    given,
    [done.x],
    { factors: { k: { type: "LogNormal", median: null, cv: 0.3 } } },
    { ...options, simulate, n_subjects: 8, seed: 7 },
  );
  assert.equal(check.n_subjects, 8);
});

/** The models of `toy_decay` whose initial concentration of `A` is drawn from `uniform(0.9, 1.1)`. */
function drawingToy(fixture) {
  const draw =
    '<listOfInitialAssignments><initialAssignment symbol="A"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply>' +
    '<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol>' +
    "<cn>0.9</cn><cn>1.1</cn></apply></math></initialAssignment></listOfInitialAssignments><listOfReactions>";
  return Object.fromEntries(
    Object.entries(models(fixture)).map(([id, sbml]) => [id, sbml.replace("<listOfReactions>", draw)]),
  );
}

test("a fit and the analyses of draws draw from drawSeed, the starts from seed", async () => {
  const fixture = record("toy_decay");
  const document = fixture.problem.problem;
  const given = drawingToy(fixture);
  const options = { compiler: await compiler() };
  const { simulate } = await host(fixture, given, options);
  const fitted = async (seed, drawSeed) =>
    (await fit(document, given, { ...options, simulate, seed, drawSeed, size: 1 })).runs[0].values[0];
  const seven = await fitted(1, 7);
  assert.equal(await fitted(1, 7), seven);
  // another seed of the starts finds the optimum of the same draws, another seed of the draws
  // another one
  assert.ok(Math.abs((await fitted(2, 7)) - seven) <= 1e-4 * seven);
  assert.ok(Math.abs((await fitted(1, 8n)) - seven) > 1e-2 * seven);
  const named = (error) => error instanceof FitProblemError && /A__0.*drawSeed/.test(error.message);
  await assert.rejects(fit(document, given, { ...options, simulate, seed: 1, size: 1 }), named);
  const at = (drawSeed) => metrics(document, given, { k: 0.2 }, { ...options, simulate, drawSeed });
  const metricsSeven = await at(7);
  assert.deepEqual(await at(7), metricsSeven);
  assert.notDeepEqual(await at(8), metricsSeven);
  await assert.rejects(at(undefined), named);
});

/** `child_seed` of `sbmlsim_abi::draws`: the seed itself for 0, else SplitMix64 of the seed and the index. */
function childSeed(seed, index) {
  if (index === 0n) return seed;
  const mask = (1n << 64n) - 1n;
  const mix = (value) => {
    let z = value & mask;
    z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & mask;
    z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & mask;
    return z ^ (z >> 31n);
  };
  return mix(seed + mix(index * 0x9e3779b97f4a7c15n));
}

test("the seeds of the conditions of a fit in a page are the ones of the engine, to the bit", async () => {
  // `gap_loss_function` with `f_GFR_Qki` drawn from `uniform(140, 160)`: two conditions, the
  // second of a child seed past 2^53
  const fixture = record("gap_loss_function");
  const document = fixture.problem.problem;
  const draw =
    '<listOfInitialAssignments><initialAssignment symbol="f_GFR_Qki"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply>' +
    '<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol>' +
    "<cn>140</cn><cn>160</cn></apply></math></initialAssignment>";
  const given = Object.fromEntries(
    Object.entries(models(fixture)).map(([id, sbml]) => [id, sbml.replace("<listOfInitialAssignments>", draw)]),
  );
  const options = { compiler: await compiler() };
  const expected = [0n, 1n].map((i) => childSeed(7n, i));
  assert.equal(expected[1], 10475110756359771709n);
  const built = build(document, given, { ...options, seed: 7 });
  assert.deepEqual(
    built.cost.request.conditions.map((c) => BigInt(c.request.seed)),
    expected,
  );
  assert.ok(built.cost.request.conditions.every((c) => String(c.request.seed) === String(BigInt(c.request.seed))));
  const { simulate } = await host(fixture, given, options);
  const seen = new Set();
  const seeing = (asked, of) => {
    for (const { request } of asked) seen.add(String(request.seed));
    return simulate(asked, of);
  };
  const done = await fit(document, given, { ...options, simulate: seeing, seed: 1, drawSeed: 7, size: 1 });
  assert.deepEqual([...seen].sort(), expected.map(String).sort());
  // the cost of python, `fitproblem.fit(document, models, seed=1, draw_seed=7, size=1)` on the
  // native engine, whose last bits (the C library of the model code) the path of the fit carries
  // to its end: within 1e-6 of itself (with KLU, the sparse solver before, within 1e-9; with the
  // sparse solver of the engine 1.4e-7; the subspace subproblem of the Gauss-Newton model since
  // 0.91, whose path ends at another point of the tolerance than the exact one's 2.488296847108764;
  // and the first step of the integrator bounded by the stop time of a segment, not by the first
  // output time, which moved it from 2.488315298473162, the same in python and in the page)
  assert.ok(Math.abs(done.cost - 2.488306431365003) <= 1e-6 * 2.488306431365003, `${done.cost}`);
});

test("an invalid drawSeed is refused by its name", async () => {
  const fixture = record("toy_decay");
  const options = { compiler: await compiler() };
  const { simulate } = await host(fixture, models(fixture), options);
  for (const drawSeed of [2 ** 60, -1]) {
    await assert.rejects(
      fit(fixture.problem.problem, models(fixture), { ...options, simulate, seed: 1, size: 1, drawSeed }),
      (error) => error instanceof RangeError && error.message.startsWith("drawSeed"),
    );
  }
});
