// The stochastic simulation of Gillespie (`settings.method: "gillespie"`) in the loader and the
// pool: a seeded run is reproducible, the points of a prepared request are independent
// replicates, the point 0 is the plain request, the events execute, and a negative net rate
// fires in reverse on request (`settings.negative_propensity: "reverse"`), and a system size
// counts the particles of a model of concentrations (`settings.system_size`).

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { EngineError, createRuntime, toCsv } from "../loader.mjs";
import { createPool } from "../pool.mjs";
import { compileSbml, nodeWorker, readModel, request, runCli, runtimeBytes, tempDir } from "./helpers.mjs";

const MATH = 'xmlns="http://www.w3.org/1998/Math/MathML"';

/** The immigration and death of `X`, an amount of particles, as `crates/host/tests/stochastic.rs`. */
const sbml = (extra = "") => `<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">
<listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
<listOfSpecies><species id="X" compartment="c" initialAmount="0" hasOnlySubstanceUnits="true" boundaryCondition="false" constant="false"/></listOfSpecies>
<listOfParameters><parameter id="k1" value="10" constant="true"/><parameter id="k2" value="0.1" constant="true"/></listOfParameters>
${extra}
<listOfReactions>
<reaction id="immigration" reversible="false"><listOfProducts><speciesReference species="X" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math ${MATH}><ci>k1</ci></math></kineticLaw></reaction>
<reaction id="death" reversible="false"><listOfReactants><speciesReference species="X" stoichiometry="1" constant="true"/></listOfReactants><kineticLaw><math ${MATH}><apply><times/><ci>k2</ci><ci>X</ci></apply></math></kineticLaw></reaction>
</listOfReactions>
</model></sbml>`;

/** The model with a rate rule of `k2`, which the method refuses. */
const RULED = sbml(`<listOfRules><rateRule variable="k2"><math ${MATH}><cn>1</cn></math></rateRule></listOfRules>`).replace('id="k2" value="0.1" constant="true"', 'id="k2" value="0.1" constant="false"');

const bits = ({ values }) => Array.from(new BigUint64Array(values.buffer, values.byteOffset, values.length));

/** A request of the method of Gillespie for `X` at 11 times, the settings `settings` added. */
const gillespie = (fields = {}, settings = {}) => {
  const base = request({ selections: ["time", "X"], seed: 7, ...fields });
  return { ...base, settings: { ...base.settings, method: "gillespie", ...settings } };
};

let runtime, model;
before(async () => {
  runtime = await createRuntime(runtimeBytes());
  model = readModel(compileSbml(sbml(), "immigration-death"));
});

test("a seeded run of Gillespie is reproducible and counts particles", async () => {
  const instance = await runtime.instantiate(model.wasm, model.json);
  const result = instance.simulate(gillespie());
  assert.deepEqual(result.columns, ["time", "X"]);
  assert.equal(result.nRows, 11);
  const x = Array.from({ length: result.nRows }, (_, i) => result.values[2 * i + 1]);
  assert.equal(x[0], 0);
  assert.ok(x.every((value) => Number.isInteger(value) && value >= 0));
  assert.ok(x[10] > 20 && x[10] < 110, `X(10) = ${x[10]} is far from its mean 63`);
  assert.deepEqual(bits(instance.simulate(gillespie())), bits(result));
  assert.notDeepEqual(bits(instance.simulate(gillespie({ seed: 8 }))), bits(result));
  // The deterministic method is the default and is named as well.
  const deterministic = instance.simulate(request({ selections: ["time", "X"] }));
  assert.deepEqual(bits(instance.simulate(gillespie({}, { method: "deterministic" }))), bits(deterministic));
  assert.ok(Math.abs(deterministic.values[21] - 100 * (1 - Math.exp(-1))) < 1e-3);
});

test("the points of a prepared request are replicates and the point 0 is the request", async () => {
  const instance = await runtime.instantiate(model.wasm, model.json);
  const plain = bits(instance.simulate(gillespie()));
  const plan = instance.prepare(gillespie());
  const points = [0, 1, 2].map((point) => bits(instance.simulatePrepared(plan, [], point)));
  assert.deepEqual(bits(instance.simulatePrepared(plan)), plain);
  assert.deepEqual(points[0], plain);
  assert.notDeepEqual(points[1], points[0]);
  assert.notDeepEqual(points[2], points[0]);
  assert.notDeepEqual(points[2], points[1]);
  [0, 1, 2].forEach((point) => assert.deepEqual(bits(instance.simulatePrepared(plan, [], point)), points[point]));
  for (const point of [-1, 0.5, NaN, 2 ** 53]) assert.throws(() => instance.simulatePrepared(plan, [], point), /is no index/);
  plan.close();

  // The points of the pool have the bits of the main thread, whichever worker runs them.
  const pool = await createPool({ ...runtime.modules, workers: 2, createWorker: nodeWorker });
  try {
    await pool.addModel("m", model.wasm, model.json);
    const prepared = await pool.prepare("m", gillespie());
    const results = await Promise.all([0, 1, 2, 2, 1, 0].map((point) => pool.simulatePrepared(prepared, [], { point })));
    assert.deepEqual(results.map(bits), [0, 1, 2, 2, 1, 0].map((point) => points[point]));
    assert.deepEqual(bits(await pool.simulatePrepared(prepared)), plain);
    assert.deepEqual(bits(await pool.simulate("m", gillespie())), plain);
    await assert.rejects(pool.simulatePrepared(prepared, [], { point: -1 }), /is no index/);
  } finally {
    pool.close();
  }
});

test("the limit of the firings and a refused model fail a run of Gillespie", async () => {
  const instance = await runtime.instantiate(model.wasm, model.json);
  assert.ok(instance.simulate(gillespie({}, { maximum_num_firings: 100000 })).nRows === 11);
  assert.throws(
    () => instance.simulate(gillespie({}, { maximum_num_firings: 5 })),
    (error) => error instanceof EngineError && error.kind === "integration" && error.flag === -1006,
  );
  assert.throws(() => instance.simulate(gillespie({}, { method: "tau_leap" })), (error) => error instanceof EngineError && error.kind === "request");
  const ruled = readModel(compileSbml(RULED, "immigration-rate-rule"));
  const refused = await runtime.instantiate(ruled.wasm, ruled.json);
  assert.ok(refused.simulate(request({ selections: ["time", "X"] })).nRows === 11);
  assert.throws(() => refused.simulate(gillespie()), (error) => error instanceof EngineError && error.kind === "unsupported" && /rate rule of k2/.test(error.message));
});

/** The reversible exchange of `X` and `Y` (50 particles) with a dose of 50 of `Y` at the time 5. */
const REVERSIBLE_DOSE = fs.readFileSync(
  path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "testdata", "models", "reversible_dose.xml"),
  "utf8",
);

test("an event executes and a negative net rate fires in reverse on request", async () => {
  const dosed = readModel(compileSbml(REVERSIBLE_DOSE, "reversible-dose"));
  const instance = await runtime.instantiate(dosed.wasm, dosed.json);
  const fields = { selections: ["time", "X", "Y"], seed: 3 };
  // the net rate of the exchange becomes negative, which fails the run by default
  for (const settings of [{}, { negative_propensity: "error" }]) {
    assert.throws(
      () => instance.simulate(gillespie(fields, settings)),
      (error) => error instanceof EngineError && error.kind === "integration" && error.flag === -1006 && /negative_propensity/.test(error.message),
    );
  }
  assert.throws(() => instance.simulate(gillespie(fields, { negative_propensity: "split" })), (error) => error instanceof EngineError && error.kind === "request");
  const reverse = gillespie(fields, { negative_propensity: "reverse" });
  const result = instance.simulate(reverse);
  assert.equal(result.nRows, 11);
  for (let row = 0; row < result.nRows; row++) {
    const [time, x, y] = result.values.subarray(3 * row, 3 * row + 3);
    // the particles are kept, and the event of the time 5 adds its 50
    assert.equal(x + y, time >= 5 ? 100 : 50);
  }
  // the replicates of the pool are the ones of the loader
  const pool = await createPool({ ...runtime.modules, workers: 2, createWorker: nodeWorker });
  try {
    await pool.addModel("m", dosed.wasm, dosed.json);
    const prepared = await pool.prepare("m", reverse);
    const plan = instance.prepare(reverse);
    for (const point of [0, 1, 5]) {
      const replicate = await pool.simulatePrepared(prepared, [], { point });
      assert.deepEqual(bits(replicate), bits(instance.simulatePrepared(plan, [], point)));
    }
    assert.deepEqual(bits(await pool.simulatePrepared(prepared, [], { point: 0 })), bits(result));
    plan.close();
    prepared.close();
  } finally {
    pool.close();
  }
});

test("the draws of distrib of the event assignments are the ones of the native engine", async () => {
  // testdata/models/event_draws.xml: the immigration and death of X with two events which
  // draw (poisson, normal plus gamma, a truncated binomial distribution). The numbers are the
  // ones of `sbmlsim-core simulate` of the native engine with the seed 3.
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
  const sbmlText = fs.readFileSync(path.join(root, "testdata/models/event_draws.xml"), "utf8");
  const drawing = readModel(compileSbml(sbmlText, "event-draws"));
  const instance = await runtime.instantiate(drawing.wasm, drawing.json);
  assert.deepEqual(instance.description.events.map((event) => event.draws), [
    ["burst__X__0", "burst__noise__0", "burst__noise__1"],
    ["late__wait__0"],
  ]);
  const fields = { seed: 3, end: 8, output: { uniform: { steps: 8 } }, selections: ["time", "X", "noise", "wait"] };
  const result = instance.simulate(gillespie(fields));
  const column = (k) => Array.from({ length: result.nRows }, (_, i) => result.values[4 * i + k]);
  assert.deepEqual(column(1), [0, 3, 7, 14, 23, 62, 64, 72, 67]);
  assert.deepEqual(column(2), [0, 0, 0, 0, 0, ...Array(4).fill(0.4984289068690174)]);
  assert.deepEqual(column(3), [0, 0, 0, 2, 2, 2, 2, 2, 2]);
  // the deterministic simulation draws the same numbers at its events
  const deterministic = instance.simulate(gillespie(fields, { method: "deterministic" }));
  assert.equal(deterministic.values[4 * 8 + 2], 0.4984289068690174);
  assert.equal(deterministic.values[4 * 8 + 3], 2);
  // the points of a prepared request draw from the child seeds of the seed
  const plan = instance.prepare(gillespie(fields));
  assert.deepEqual(bits(instance.simulatePrepared(plan, [], 0)), bits(result));
  const other = instance.simulatePrepared(plan, [], 1);
  assert.notEqual(other.values[4 * 8 + 2], 0.4984289068690174);
  plan.close();
  // without a seed the model is refused
  const unseeded = gillespie(fields, { method: "deterministic" });
  delete unseeded.seed;
  assert.throws(
    () => instance.simulate(unseeded),
    (error) => error instanceof EngineError && error.kind === "request" && /burst__X__0.*event assignments.*seed/.test(error.message),
  );
});

test("a system size counts the particles of the amounts of the model", async () => {
  const dir = compileSbml(sbml(), "immigration-death-system-size");
  const sized = readModel(dir);
  const instance = await runtime.instantiate(sized.wasm, sized.json);
  // no system size is the system size 1
  assert.deepEqual(bits(instance.simulate(gillespie({}, { system_size: 1 }))), bits(instance.simulate(gillespie())));
  // with the system size 4 an amount is a number of quarters, and the firings come four times as fast
  const steps = gillespie({ output: "integrator_steps" }, { system_size: 4 });
  const fired = instance.simulate(steps);
  const x = Array.from({ length: fired.nRows }, (_, i) => fired.values[2 * i + 1]);
  assert.ok(x.every((value) => Number.isInteger(4 * value) && value >= 0));
  assert.ok(x.slice(1, -1).every((value, i) => Math.abs(value - x[i]) === 0.25));
  assert.ok(fired.nRows > 400 && fired.nRows < 700, `${fired.nRows} rows`);
  assert.ok(x.at(-1) > 40 && x.at(-1) < 90, `X(10) = ${x.at(-1)} is far from its mean 63`);
  // the bits of the native engine and of wasmtime: a system size of steps which no double holds
  const tenths = gillespie({ output: "integrator_steps" }, { system_size: 10 });
  const result = instance.simulate(tenths);
  const files = tempDir("sbmlsim-core-system-size-");
  const requestFile = path.join(files, "request.json");
  const sbmlFile = path.join(files, "model.xml");
  fs.writeFileSync(requestFile, JSON.stringify(tenths));
  fs.writeFileSync(sbmlFile, sbml());
  assert.equal(toCsv(result), runCli(["simulate", sbmlFile, requestFile]).toString());
  assert.equal(toCsv(result), runCli(["simulate", "--browser", dir, requestFile]).toString());
  // the flag of the command line is the setting
  const plain = path.join(files, "plain.json");
  fs.writeFileSync(plain, JSON.stringify(gillespie({ output: "integrator_steps" })));
  assert.equal(toCsv(result), runCli(["simulate", sbmlFile, plain, "--system-size", "10"]).toString());
  // the replicates of the pool are the ones of the loader
  const times = gillespie({}, { system_size: 10 });
  const pool = await createPool({ ...runtime.modules, workers: 2, createWorker: nodeWorker });
  try {
    await pool.addModel("m", sized.wasm, sized.json);
    const prepared = await pool.prepare("m", times);
    const plan = instance.prepare(times);
    for (const point of [0, 1, 5]) {
      const replicate = await pool.simulatePrepared(prepared, [], { point });
      assert.deepEqual(bits(replicate), bits(instance.simulatePrepared(plan, [], point)));
      assert.ok(Array.from({ length: replicate.nRows }, (_, i) => replicate.values[2 * i + 1]).some((value) => !Number.isInteger(value)));
    }
    assert.deepEqual(bits(await pool.simulate("m", times)), bits(instance.simulate(times)));
    plan.close();
    prepared.close();
    await assert.rejects(pool.simulate("m", gillespie({}, { system_size: 0 })), (error) => error.kind === "request" && /settings\.system_size/.test(error.message));
  } finally {
    pool.close();
  }
  // a system size which is not positive and finite is refused, by every method
  for (const system_size of [0, -1, -1e-300, "large"]) {
    for (const method of ["gillespie", "deterministic"]) {
      assert.throws(() => instance.simulate(gillespie({}, { method, system_size })), (error) => error instanceof EngineError && error.kind === "request");
    }
  }
  assert.throws(() => instance.simulate(gillespie({}, { system_size: -1 })), /settings\.system_size -1/);
  // a deterministic simulation ignores it
  const deterministic = gillespie({}, { method: "deterministic" });
  assert.deepEqual(bits(instance.simulate(gillespie({}, { method: "deterministic", system_size: 10 }))), bits(instance.simulate(deterministic)));
});
