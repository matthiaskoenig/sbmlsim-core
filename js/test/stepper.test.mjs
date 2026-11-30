// The stepper of the JavaScript host: a model of `engine.wasm` advanced from a given state one
// interval at a time, against one simulation of the same instance, its copies by state and the
// names of the stepper of python.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { before, test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { createRuntime, ENGINE_SECTION, EngineError, Stepper } from "../loader.mjs";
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

/**
 * Whether `a` is `b` within 3000 times the tolerances of the integration (rtol 1e-12, atol 1e-14),
 * the rule of `python/tests/test_stepper.py`.
 */
function close(a, b) {
  return a.every((value, i) => Math.abs(value - b[i]) <= 3000 * (1e-12 * Math.abs(b[i]) + 1e-14));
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
  // the rules of `python/tests/test_stepper_oracle.py`, each three times the worst measured: a
  // selection within 200 (rtol peak + atol), but the concentration of `acoa`, which the changes of
  // the engine keep where roadrunner keeps its amount, and the selection of a state row by row
  // within 15000 (rtol |y| + atol_eff), a rate of change within 2e5 (rtol peak + atol), an
  // elasticity within 200 (rtol peak + atol) + 4 eps |R| / h of the central difference of
  // roadrunner, the second term the rounding of the difference quotient of the engine
  const record = JSON.parse(readFileSync(path.join(ORACLE, "droplets_iri_liver_onestep.json"), "utf8"));
  const compiler = await createCompiler({ compiler: compilerWasm() });
  const model = compiler.compile(readFileSync(path.join(ORACLE, record.model), "utf8"));
  const loaded = await runtime.instantiate(model.wasm, model.description);
  const { relative_tolerance: rtol, absolute_tolerance: atol, maximum_num_steps } = record.integrator;
  const stepper = loaded.stepper({
    settings: { relative_tolerance: rtol, absolute_tolerance: { scalar: atol }, maximum_num_steps },
    changes: record.changes,
  });
  const compartment = Object.fromEntries(
    model.description.states.filter((s) => s.kind.species).map((s) => [s.id, s.kind.species.compartment]),
  );
  const sizes = [...new Set(Object.values(compartment))].sort();
  const names = record.selections;
  const pairs = record.elasticity_selections.map((name) => name.slice(4, -1).split(", "));
  const of = [...pairs.map(([rate]) => rate), ...pairs.map(([, species]) => `[${species}]`)];
  const others = [...record.rate_selections, ...record.elasticity_selections, ...sizes, ...of];
  const rows = [];
  const extra = [];
  const read = () => {
    rows.push(stepper.values(names));
    extra.push(stepper.values(others));
  };
  read();
  for (const t of record.times.slice(1)) {
    stepper.advance(t);
    read();
  }
  const within = (found, expected, factor, what) => {
    expected[0].forEach((_, j) => {
      const peak = Math.max(...expected.map((row) => Math.abs(row[j])));
      const worst = Math.max(...found.map((row, k) => Math.abs(row[j] - expected[k][j])));
      assert.ok(worst <= factor * (rtol * peak + atol), `${what[j]}: ${worst}`);
    });
  };
  const columns = (table, from, to) => table.map((row) => [...row].slice(from, to));
  const kept = names.map((name, j) => (name === "[acoa]" ? -1 : j)).filter((j) => j >= 0);
  const pick = (table) => table.map((row) => kept.map((j) => row[j]));
  within(pick(rows), pick(record.values), 200, kept.map((j) => names[j]));
  const m = record.rate_selections.length;
  const e = record.elasticity_selections.length;
  within(columns(extra, 0, m), record.rates, 2e5, record.rate_selections);
  const k = m + e + sizes.length;
  pairs.forEach(([, species], j) => {
    const peak = Math.max(...record.elasticities_reference.map((row) => Math.abs(row[j])));
    extra.forEach((row, r) => {
      const size = row[m + e + sizes.indexOf(compartment[species])];
      const h = 6.055454452393343e-6 * Math.max(Math.abs(row[k + e + j]), atol / size / rtol);
      const rounding = (4 * Number.EPSILON * Math.abs(row[k + j])) / h;
      const difference = Math.abs(row[m + j] - record.elasticities_reference[r][j]);
      assert.ok(difference <= 200 * (rtol * peak + atol) + rounding, `${record.elasticity_selections[j]} at ${r}`);
    });
  });
  names.forEach((name, j) => {
    const state = name.replace(/^\[|\]$/g, "");
    const tolerance = record.integrator.absolute_tolerances[state];
    if (name === "[acoa]" || tolerance === undefined) return;
    rows.forEach((row, k) => {
      const size = name.startsWith("[") ? extra[k][m + e + sizes.indexOf(compartment[state])] : 1;
      const expected = record.values[k][j];
      assert.ok(Math.abs(row[j] - expected) <= 15000 * (rtol * Math.abs(expected) + tolerance / size), `${name} at ${k}`);
    });
  });
  const acoa = names.indexOf("[acoa]");
  assert.ok(rows.every((row) => Math.abs(row[acoa] - 0.1) < 1e-12));
  // the bits of engine.wasm, which every JavaScript host gives; the native engine of python
  // agrees within the tolerances of the integrator, not to the bit (the pow of its C library)
  assert.equal(fnv(rows.flatMap((row) => [...row])), 0xce2b4196e14c9cecn);
});

test("rates of change, elasticities and values set by selection", async () => {
  const stepper = (await instance()).stepper({ settings: SETTINGS, changes: CHANGES });
  stepper.advance(30);
  const [sExt, position] = stepper.values(["S_ext'", "position'"]);
  assert.ok(sExt < 0 && position === 0);
  const elasticity = stepper.values(["uec(SIM, S_ext)"])[0];
  const [c] = stepper.values(["[S_ext]"]);
  const h = 1e-4 * c;
  const rate = (value) => {
    const copy = stepper.copy();
    copy.setValues({ "[S_ext]": value });
    const [v] = copy.values(["SIM"]);
    copy.close();
    return v;
  };
  const expected = (rate(c + h) - rate(c - h)) / (2 * h);
  assert.ok(Math.abs(elasticity - expected) <= 1e-6 * Math.abs(expected), `${elasticity} ${expected}`);
  assert.throws(() => stepper.values(["nothing'"]), (e) => e.kind === "request");

  // one value after the other: a compartment keeps the amounts, the concentration after it is one
  // in the new size
  const [amount] = stepper.values(["S_ext"]);
  stepper.setValues([["Vext", 3], ["[P_ext]", 1]]);
  const [size, kept, pExt] = stepper.values(["Vext", "S_ext", "P_ext"]);
  assert.equal(size, 3);
  assert.equal(kept, amount);
  assert.ok(Math.abs(pExt - 3) < 1e-14);
  assert.deepEqual(bits(stepper.state), bits(stepper.values(stepper.stateIds)));
  const state = stepper.state;
  assert.throws(() => stepper.setValues({ protein: 1 }), (e) => e.kind === "request");
  assert.throws(() => stepper.setValues({ S: NaN }), TypeError);
  assert.deepEqual(bits(stepper.state), bits(state));
});

test("an instance whose memory holds no other stepper refuses it, and its steppers go on", async () => {
  const bytes = runtimeBytes();
  const engine = await WebAssembly.compile(bytes.engine);
  const [section] = WebAssembly.Module.customSections(engine, ENGINE_SECTION);
  const { memory_minimum_pages: minimum } = JSON.parse(new TextDecoder().decode(section));
  // 4 MiB over the minimum of the memory of the engine
  const small = await createRuntime({ ...bytes, engine, maxMemoryPages: minimum + 64 });
  const loaded = await small.instantiate(cell.wasm, cell.description);
  const steppers = [];
  let refused = null;
  for (let k = 0; k < 10000 && refused === null; k += 1) {
    try {
      steppers.push(loaded.stepper({ settings: SETTINGS, changes: CHANGES }));
    } catch (error) {
      refused = error;
    }
  }
  assert.ok(refused instanceof EngineError && refused.kind === "request", String(refused));
  assert.match(refused.message, /does not hold another stepper/);
  assert.ok(steppers.length > 1, `${steppers.length} steppers`);
  assert.throws(() => steppers[0].copy(), /does not hold another stepper/);
  assert.equal(loaded.trapped, false);
  // the steppers made before keep their memory and advance
  for (const stepper of steppers) stepper.advance(1);
  steppers.forEach((stepper) => stepper.close());
  // a released stepper gives its memory back to the next one
  assert.ok(loaded.stepper({ settings: SETTINGS, changes: CHANGES }).advance(1).steps > 0);
});
