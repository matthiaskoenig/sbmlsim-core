// The stepper of the JavaScript host: a model of `engine.wasm` advanced from a given state one
// interval at a time, against one simulation of the same instance, its copies by state and the
// names of the stepper of python.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { before, test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { createRuntime, EngineError, Stepper } from "../loader.mjs";
import { CELL_SBML, ROOT, compilerWasm, request, runtimeBytes } from "./helpers.mjs";

/** The tolerances of the tests of the stepper of the engine on the cell model. */
const SETTINGS = { relative_tolerance: 1e-12, absolute_tolerance: { scalar: 1e-14 } };

/** A cell of the tests of the engine: its pattern, protein, position and external substrate. */
const CHANGES = { pattern: 7, protein_ext: 0.4, position: 0.3, "[S_ext]": 2 };

let runtime;
let cell;

before(async () => {
  runtime = await createRuntime(runtimeBytes());
  const compiler = await createCompiler({ compiler: compilerWasm() });
  cell = compiler.compile(readFileSync(CELL_SBML, "utf8"));
});

/** A new instance of the cell model. */
function instance() {
  return runtime.instantiate(cell.wasm, cell.description);
}

const bits = (values) => Array.from(new BigUint64Array(Float64Array.from(values).buffer));

/** Whether `a` is `b` within the tolerance of the tests of the engine. */
function close(a, b) {
  return a.every((value, i) => Math.abs(value - b[i]) <= 1e-6 * Math.abs(b[i]) + 1e-9);
}

/** The states after `n` advances of `dt` from the state and the time of the stepper. */
function series(stepper, dt, n) {
  return Array.from({ length: n }, () => stepper.advance(stepper.time + dt).state);
}

test("the members of the stepper are the ones of python", async () => {
  const names = JSON.parse(
    readFileSync(path.join(ROOT, "js", "test", "fixtures", "stepper_names.json"), "utf8"),
  );
  const own = (object) =>
    Object.getOwnPropertyNames(object).filter((name) => name !== "constructor" && !name.startsWith("_"));
  const expected = [
    ...Object.values(names.stepper).filter((name) => name !== null),
    ...Object.keys(names.javascript),
  ];
  assert.deepEqual(own(Stepper.prototype).sort(), expected.sort());
  for (const key of Object.keys(names.absent)) assert.equal(names.stepper[key], null);
  const loaded = await instance();
  assert.equal(typeof loaded[names.loaded_model.stepper], "function");
  const stepper = loaded.stepper({ settings: SETTINGS, changes: CHANGES });
  assert.deepEqual(Object.keys(stepper.advance(1)).sort(), Object.values(names.advance_result).sort());
});

test("a chain of advances is one simulation", async () => {
  const loaded = await instance();
  const names = ["time", ...cell.description.selections.map((s) => s.id)];
  const times = Array.from({ length: 61 }, (_, k) => 4 * k);
  const simulated = loaded.simulate(
    request({
      start: 0,
      end: 240,
      output: { times },
      preinit: Object.entries(CHANGES),
      selections: names,
      settings: { ...request().settings, ...SETTINGS },
    }),
  );
  const row = (k) => simulated.values.subarray(k * names.length, (k + 1) * names.length);
  const stepper = loaded.stepper({ settings: SETTINGS, changes: CHANGES });
  assert.ok(stepper instanceof Stepper);
  assert.equal(stepper.time, 0);
  assert.ok(close(stepper.values(names), row(0)));
  let steps = 0;
  for (let k = 1; k < times.length; k += 1) {
    const advanced = stepper.advance(times[k]);
    steps += advanced.steps;
    assert.equal(advanced.time, times[k]);
    assert.equal(stepper.time, times[k]);
    assert.ok(advanced.state instanceof Float64Array);
    assert.deepEqual(bits(advanced.state), bits(stepper.state));
    assert.ok(advanced.rejected >= 0);
    assert.ok(close(stepper.values(names), row(k)), `at ${times[k]}`);
  }
  assert.ok(steps > times.length);
});

test("the state and the parameters are described", async () => {
  const stepper = (await instance()).stepper({ settings: SETTINGS, changes: CHANGES });
  assert.equal(stepper.stateIds.length, cell.description.states.length);
  assert.deepEqual(bits(stepper.values(stepper.stateIds)), bits(stepper.state));
  assert.deepEqual(stepper.parameterIds, cell.description.parameters.map((p) => p.id));
  assert.equal(stepper.parameters[stepper.parameterIds.indexOf("position")], 0.3);
});

test("an advance from a given state, a set state and set parameters", async () => {
  const loaded = await instance();
  const [a, b, c] = [0, 1, 2].map(() => loaded.stepper({ settings: SETTINGS, changes: CHANGES }));
  for (const stepper of [a, b]) stepper.advance(30);
  const changed = Float64Array.from(a.state);
  changed[0] *= 0.5;
  a.setState(changed, 40);
  assert.deepEqual(bits(a.state), bits(changed));
  assert.equal(a.time, 40);
  a.advance(70);
  assert.deepEqual(bits(b.advance(70, { state: changed, t0: 40 }).state), bits(a.state));
  a.setState(changed);
  assert.equal(a.time, 70);

  for (const stepper of [b, c]) stepper.setState(changed, 70);
  b.setParameters({ SIM_Km_S: 2.5 });
  assert.equal(b.parameters[b.parameterIds.indexOf("SIM_Km_S")], 2.5);
  const d = b.copy();
  for (const stepper of [b, c, d]) stepper.advance(90);
  assert.notDeepEqual(bits(b.state), bits(c.state));
  assert.deepEqual(bits(d.state), bits(b.state));
  assert.throws(() => b.setParameters({ "no such parameter": 1 }), (e) => e instanceof EngineError && e.kind === "request");
  assert.throws(() => b.setParameters(new Map([["SIM_Km_S", NaN]])), (e) => e.kind === "request");
});

test("a copy advances with the bits of its source, on its instance", async () => {
  const loaded = await instance();
  const source = loaded.stepper({ settings: SETTINGS, changes: CHANGES });
  series(source, 1, 10);
  source.setParameters({ position: 0.6 });
  const copy = source.copy();
  assert.deepEqual(bits(copy.state), bits(source.state));
  assert.equal(copy.time, source.time);
  assert.deepEqual(series(source, 1, 10).map(bits), series(copy, 1, 10).map(bits));
  assert.deepEqual(bits(copy.parameters), bits(source.parameters));
  // a stepper of another instance of the same model advances with the same bits
  const other = (await instance()).stepper({ settings: SETTINGS, changes: CHANGES });
  const again = loaded.stepper({ settings: SETTINGS, changes: CHANGES });
  assert.deepEqual(series(other, 2, 5).map(bits), series(again, 2, 5).map(bits));
});

test("refusals leave the stepper usable, and a closed stepper is refused", async () => {
  const loaded = await instance();
  const stepper = loaded.stepper({ settings: SETTINGS, changes: CHANGES });
  const state = stepper.state;
  const refused = (e) => e instanceof EngineError && e.kind === "request";
  assert.throws(() => stepper.advance(1, { state: state.subarray(1) }), refused);
  assert.throws(() => stepper.advance(-1), refused);
  assert.throws(() => stepper.setState(state, Infinity), refused);
  assert.throws(() => stepper.values(["time", "no such selection"]), /no selection/);
  assert.deepEqual(bits(stepper.state), bits(state));
  stepper.advance(1);
  assert.throws(() => loaded.stepper({ changes: { "no such id": 1 } }), refused);
  assert.throws(() => loaded.stepper({ settings: { no_such_setting: 1 } }), /settings/);
  assert.throws(() => loaded.stepper({ changes: { position: NaN } }), TypeError);
  stepper.close();
  stepper.close();
  assert.throws(() => stepper.advance(2), /closed/);
  assert.equal(loaded.simulate(request()).nRows, 11);
});

test("the default settings are the ones of a simulation", async () => {
  const advanced = (await instance()).stepper().advance(10);
  assert.ok(advanced.steps > 0);
  assert.ok(advanced.state.every(Number.isFinite));
});

test("an engine without steppers is an UnsupportedError", async () => {
  const loaded = await instance();
  loaded.exports = { ...loaded.exports, engine_stepper_new: undefined };
  assert.throws(() => loaded.stepper(), (e) => e.name === "UnsupportedError" && e.kind === "unsupported");
});

/** The record of `scripts/stepper_oracle.py`, a chain of `oneStep` of roadrunner. */
const ORACLE = path.join(ROOT, "testdata", "stepper");

/** The FNV-1a hash of the bits of the values. */
function fnv(values) {
  let hash = 0xcbf29ce484222325n;
  for (const byte of new Uint8Array(Float64Array.from(values).buffer)) {
    hash = ((hash ^ BigInt(byte)) * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return hash;
}

test("the chain of the cell model of a tissue is the one of roadrunner", async () => {
  // the rule of `python/tests/test_stepper_oracle.py`: within 1000 times the tolerances of the
  // integrator relative to the peak of a selection, but the concentration of `acoa`, which the
  // changes of the engine keep where roadrunner keeps its amount
  const record = JSON.parse(readFileSync(path.join(ORACLE, "droplets_iri_liver_onestep.json"), "utf8"));
  const compiler = await createCompiler({ compiler: compilerWasm() });
  const model = compiler.compile(readFileSync(path.join(ORACLE, record.model), "utf8"));
  const loaded = await runtime.instantiate(model.wasm, model.description);
  const { relative_tolerance: rtol, absolute_tolerance: atol, maximum_num_steps } = record.integrator;
  const stepper = loaded.stepper({
    settings: { relative_tolerance: rtol, absolute_tolerance: { scalar: atol }, maximum_num_steps },
    changes: record.changes,
  });
  const names = record.selections;
  const rows = [stepper.values(names)];
  for (const t of record.times.slice(1)) {
    stepper.advance(t);
    rows.push(stepper.values(names));
  }
  names.forEach((name, j) => {
    const peak = Math.max(...record.values.map((row) => Math.abs(row[j])));
    const worst = Math.max(...rows.map((row, k) => Math.abs(row[j] - record.values[k][j])));
    if (name === "[acoa]") {
      assert.ok(rows.every((row) => Math.abs(row[j] - 0.1) < 1e-12), name);
    } else {
      assert.ok(worst <= 1000 * (rtol * peak + atol), `${name}: ${worst}`);
    }
  });
  // the bits of engine.wasm, which every JavaScript host gives; the native engine of python
  // agrees within the tolerances of the integrator, not to the bit (the pow of its C library)
  assert.equal(fnv(rows.flatMap((row) => [...row])), 0xce2b4196e14c9cecn);
});
