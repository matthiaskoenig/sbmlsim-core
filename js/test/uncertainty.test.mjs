// The propagation of uncertainty and the moments of an uncertain value in the JavaScript host
// (`uncertainty.mjs`): every name of `sbmlsim_core.uncertainty` run by `compiler.wasm`.
//
// The decisive check is that a page gives what python gives, bit for bit: `fixtures/uncertainty.json`
// holds every replay of the oracle fixture of sbmlsim (`testdata/sampling/propagation.json`) as
// python ran it natively, with every block it asked for, its rounds, record, summary and report,
// and the moments of every uncertain value (`fixtures/make_uncertainty.py`); a page replays its
// asks and tells in every call, so the replays here also hold that replay to the propagation of
// python.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { UncertaintyError, createUncertainty } from "../uncertainty.mjs";
import { ROOT, compilerWasm } from "./helpers.mjs";

const FIXTURE = JSON.parse(
  readFileSync(path.join(ROOT, "js", "test", "fixtures", "uncertainty.json"), "utf8"),
);

let uncertaintyPromise = null;

/** The uncertainty of the `compiler.wasm` of the runtime, created once. */
function uncertaintyOf() {
  uncertaintyPromise ??= createCompiler({ compiler: compilerWasm() }).then((compiler) =>
    createUncertainty({ compiler }),
  );
  return uncertaintyPromise;
}

/** A value of the fixture with its tagged non-finite doubles as numbers. */
function fromFixture(value) {
  if (Array.isArray(value)) return value.map(fromFixture);
  if (value !== null && typeof value === "object") {
    if (Object.keys(value).length === 1 && typeof value.$ === "string") return Number(value.$.replace("inf", "Infinity"));
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, fromFixture(item)]));
  }
  return value;
}

/** A result as plain arrays, objects and numbers, a `BigInt` as a number. */
function canonical(value) {
  if (typeof value === "bigint") return Number(value);
  if (ArrayBuffer.isView(value) || Array.isArray(value)) return Array.from(value, canonical);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, canonical(item)]));
  }
  return value;
}

/** The path of the first difference of two canonical values, the doubles by their bits. */
function difference(actual, expected, at = "") {
  if (typeof expected === "number") {
    return typeof actual === "number" && Object.is(actual, expected)
      ? null
      : `${at}: ${String(actual)} instead of ${String(expected)}`;
  }
  if (Array.isArray(expected)) {
    if (!Array.isArray(actual) || actual.length !== expected.length) {
      return `${at}: ${JSON.stringify(actual)?.slice(0, 80)} instead of an array of ${expected.length}`;
    }
    for (let k = 0; k < expected.length; k += 1) {
      const found = difference(actual[k], expected[k], `${at}[${k}]`);
      if (found) return found;
    }
    return null;
  }
  if (expected !== null && typeof expected === "object") {
    const keys = Object.keys(expected).sort();
    if (actual === null || typeof actual !== "object" || Object.keys(actual).sort().join() !== keys.join()) {
      return `${at}: the keys ${Object.keys(actual ?? {})} instead of ${keys}`;
    }
    for (const key of keys) {
      const found = difference(actual[key], expected[key], `${at}.${key}`);
      if (found) return found;
    }
    return null;
  }
  return actual === expected ? null : `${at}: ${JSON.stringify(actual)} instead of ${JSON.stringify(expected)}`;
}

/** A name in camelCase of a name of python. */
function camel(name) {
  return name.replace(/_([a-z0-9])/g, (_, letter) => letter.toUpperCase());
}

test("every name of python is a name of the uncertainty", async () => {
  const uncertainty = await uncertaintyOf();
  const own = Object.keys(uncertainty).filter((key) => typeof uncertainty[key] === "function");
  assert.deepEqual(own.sort(), FIXTURE.functions.map(camel).sort());
  const constants = Object.fromEntries(
    Object.entries(uncertainty).filter(([, value]) => typeof value !== "function"),
  );
  assert.equal(difference(canonical(constants), fromFixture(FIXTURE.constants)), null);
  assert.ok(Object.isFrozen(uncertainty.DESIGNS));
  assert.throws(() => {
    uncertainty.Propagation = null;
  }, TypeError);
});

test("every replay asks for the draws and decides as python, bit for bit", async () => {
  const uncertainty = await uncertaintyOf();
  for (const replay of FIXTURE.replays) {
    const request = fromFixture(replay.request);
    const propagation = new uncertainty.Propagation(request);
    const asked = [];
    let tells = 0;
    for (let ask = propagation.ask(); ask.kind !== "done"; ask = propagation.ask()) {
      if (ask.kind === "draws") {
        asked.push(ask);
        continue;
      }
      assert.equal(ask.kind, "pending");
      for (const [start, stop] of ask.blocks) {
        const tell = fromFixture(replay.tells[tells]);
        assert.deepEqual([tell.start, tell.stop], [start, stop], replay.name);
        propagation.tell(start, stop, tell.outputs);
        tells += 1;
      }
    }
    assert.equal(tells, replay.tells.length, replay.name);
    const found = {
      asked: canonical(asked),
      rounds: canonical(propagation.rounds()),
      record: canonical(propagation.record()),
      summary: canonical(propagation.summary()),
      report: canonical(propagation.report()),
      n: propagation.n,
      warnings: propagation.warnings,
    };
    for (const [key, value] of Object.entries(found)) {
      assert.equal(difference(value, canonical(fromFixture(replay[key]))), null, `${replay.name}.${key}`);
    }
  }
});

test("the moments of every uncertain value are those of python", async () => {
  const uncertainty = await uncertaintyOf();
  let errors = 0;
  for (const entry of FIXTURE.moments) {
    const args = fromFixture(entry.args);
    if (entry.error) {
      assert.throws(
        () => uncertainty.uncertainMoments(...args),
        (error) => error instanceof UncertaintyError && error.kind === entry.error.kind && error.message === entry.error.message,
        entry.name,
      );
      errors += 1;
      continue;
    }
    assert.equal(difference(canonical(uncertainty.uncertainMoments(...args)), entry.result), null, entry.name);
  }
  assert.equal(errors, 2);
  // the warnings of an integral go to `warn`, none of these
  const warnings = [];
  uncertainty.uncertainMoments(fromFixture(FIXTURE.moments[0].args)[0], null, { warn: (m) => warnings.push(m) });
  assert.deepEqual(warnings, []);
});

test("a propagation refuses what python refuses and keeps a seed of 64 bits", async () => {
  const uncertainty = await uncertaintyOf();
  const variables = [{ key: "k", distribution: { type: "Uniform", lower: 0, upper: 1, relative: null } }];
  assert.throws(
    () => new uncertainty.Propagation({ scenarios: ["a"], variables, n: 0 }),
    (error) => error instanceof UncertaintyError && error.message === "The number of draws `n` 0 must be positive.",
  );
  assert.throws(() => new uncertainty.Propagation(null), TypeError);
  const largest = new uncertainty.Propagation({ scenarios: ["a"], variables, n: 4, seed: 2n ** 64n - 1n });
  assert.equal(largest.record().seed, 2n ** 64n - 1n);
  const drawn = new uncertainty.Propagation({ scenarios: ["a"], variables, n: 4, outputs: ["y"] });
  assert.ok(Number.isSafeInteger(drawn.record().seed));
  const ask = drawn.ask();
  assert.ok(ask.values.k.values instanceof Float64Array);
  assert.throws(() => drawn.tell(0, 4, { a: { y: [1, 2, 3] } }), /has 3 values for the 4 draws 0-4/);
  // a refused tell is not kept
  drawn.tell(0, 4, { a: { y: [1, Number.NaN, 3, 4] } });
  const [row] = drawn.summary({ quantiles: [0.5] });
  assert.deepEqual([row.n, row.n_failed, row["q0.5"]], [3, 1, 3]);
  assert.deepEqual(drawn.ask(), { kind: "done" });
});

test("a propagation of many blocks keeps its state in the module, a tell sends its block only", async () => {
  const compiler = await createCompiler({ compiler: compilerWasm() });
  const calls = [];
  const exports = Object.assign(Object.create(null), compiler.exports, {
    sampling_call: (request, requestLength, values, valuesLength, out) => {
      calls.push({ requestLength, valuesLength });
      return compiler.exports.sampling_call(request, requestLength, values, valuesLength, out);
    },
  });
  const uncertainty = createUncertainty({ compiler: { ...compiler, exports } });
  const variables = [{ key: "k", distribution: { type: "Uniform", lower: 0, upper: 1, relative: null } }];
  const propagation = new uncertainty.Propagation({ scenarios: ["a"], variables, n: 4096, block_size: 32, seed: 5 });
  const blocks = [];
  for (let ask = propagation.ask(); ask.kind === "draws"; ask = propagation.ask()) blocks.push(ask);
  assert.equal(blocks.length, 128);
  const tells = [];
  for (const { start, stop, values } of blocks) {
    const before = calls.length;
    propagation.tell(start, stop, { a: { y: values.k.values } });
    assert.equal(calls.length, before + 1);
    tells.push(calls.at(-1));
  }
  // every tell the same bytes: its 32 doubles and a request of the same length, none of the tells before
  assert.ok(tells.every((call) => call.valuesLength === 32 * 8));
  const lengths = tells.map((call) => call.requestLength);
  assert.ok(Math.max(...lengths) - Math.min(...lengths) < 16, `${Math.min(...lengths)}..${Math.max(...lengths)}`);
  assert.deepEqual(propagation.ask(), { kind: "done" });
  const [row] = propagation.summary({ quantiles: [0.5] });
  assert.equal(row.n, 4096);
  propagation.close();
  assert.throws(() => propagation.ask(), /closed/);
  propagation.close();
});

test("the moments and a propagation read the units of the host", async () => {
  const compiler = await createCompiler({ compiler: compilerWasm() });
  const uncertainty = createUncertainty({ compiler });
  const normal = {
    type: "Normal",
    mean: { value: 1, unit: "IU_x" },
    sd: { value: 100, unit: "milliIU_x" },
    cv: null,
  };
  const [mean, sd] = uncertainty.uncertainMoments(normal, "milliIU_x", { units: { IU_x: "0.6 * microgram" } });
  assert.ok(Math.abs(mean - 1000) < 1e-9);
  assert.ok(Math.abs(sd - 100) < 1e-9);
  const propagation = new uncertainty.Propagation({
    scenarios: ["default"],
    variables: [{ key: "a", distribution: normal }],
    seed: 1,
    n: 8,
    outputs: ["y"],
    unit_definitions: { IU_x: "0.6 * microgram" },
  });
  const asked = propagation.ask();
  assert.equal(asked.kind, "draws");
  assert.equal(asked.values.a.unit, "IU_x");
  propagation.close();
});

test("a record keeps an SId inf or nan as text and its infinite bound as the double", async () => {
  const uncertainty = await uncertaintyOf();
  const truncated = { type: "Truncated", distribution: { type: "Normal", mean: 1, sd: 1, cv: null }, lower: 0, upper: Infinity };
  const propagation = new uncertainty.Propagation({
    scenarios: ["inf"],
    variables: [{ key: "nan", targets: ["inf"], distribution: truncated }],
    outputs: ["nan"],
    n: 4,
    seed: 1,
    hypotheses: [{ output: "nan", greater: -Infinity, at_least: 0.5, scenario: "inf" }],
  });
  const record = propagation.record();
  propagation.close();
  assert.deepEqual(record.scenarios, ["inf"]);
  assert.equal(record.variables[0].key, "nan");
  assert.deepEqual(record.variables[0].targets, ["inf"]);
  assert.equal(record.variables[0].distribution.upper, Infinity);
  assert.equal(record.hypotheses[0].greater, -Infinity);
});
