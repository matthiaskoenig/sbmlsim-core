// The sensitivity analysis and the chaos expansion in the JavaScript host (`sensitivity.mjs`,
// `chaos.mjs`): every function of `sbmlsim_core.sensitivity` and `sbmlsim_core.chaos` run by
// `compiler.wasm`.
//
// The decisive check is that a page gives what python gives, bit for bit, and the errors of
// python with their class and message: `fixtures/sensitivity.json` holds the calls of python with
// their results, which python computed natively (`fixtures/make_sensitivity.py`), among them every
// fit of the oracle fixture of sbmlsim (`testdata/sampling/chaos.json`), and every call runs here
// through `compiler.wasm` with the arguments of JavaScript.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { ChaosError, createChaos } from "../chaos.mjs";
import { createCompiler } from "../compile.mjs";
import { SensitivityError, createSensitivity } from "../sensitivity.mjs";
import { ROOT, compilerWasm } from "./helpers.mjs";

const FIXTURE = JSON.parse(
  readFileSync(path.join(ROOT, "js", "test", "fixtures", "sensitivity.json"), "utf8"),
);

let modulesPromise = null;

/** The sensitivity analysis and the expansion of the `compiler.wasm` of the runtime, created once. */
function modules() {
  modulesPromise ??= createCompiler({ compiler: compilerWasm() }).then((compiler) => ({
    sensitivity: createSensitivity({ compiler }),
    chaos: createChaos({ compiler }),
  }));
  return modulesPromise;
}

/** A name in camelCase of a name of python. */
function camel(name) {
  return name.replace(/_([a-z0-9])/g, (_, letter) => letter.toUpperCase());
}

/** A value of the fixture with its tagged doubles and integers as numbers and BigInts. */
function fromFixture(value) {
  if (Array.isArray(value)) return value.map(fromFixture);
  if (value !== null && typeof value === "object") {
    const keys = Object.keys(value);
    if (keys.length === 1 && typeof value.$ === "string") return Number(value.$.replace("inf", "Infinity"));
    if (keys.length === 1 && typeof value.bigint === "string") return BigInt(value.bigint);
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, fromFixture(item)]));
  }
  return value;
}

/** A result as plain arrays, objects with their keys in camelCase and numbers. */
function canonical(value) {
  if (ArrayBuffer.isView(value) || Array.isArray(value)) return Array.from(value, canonical);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [camel(key), canonical(item)]));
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

/** Runs a call of the fixture in JavaScript: the result, or the error thrown. */
function run(found, entry) {
  const args = fromFixture(entry.args);
  const options = Object.fromEntries(
    Object.entries(fromFixture(entry.kwargs)).map(([key, value]) => [camel(key), value]),
  );
  return found[entry.module][camel(entry.function)](...args, options);
}

test("every function of python is a function of the sensitivity analysis and the expansion", async () => {
  const found = await modules();
  // the callables of `__all__` of both modules of python, each called by the fixture
  assert.equal(FIXTURE.functions.sensitivity.length, 9);
  assert.equal(FIXTURE.functions.chaos.length, 5);
  for (const module of ["sensitivity", "chaos"]) {
    const functions = new Set(FIXTURE.functions[module].map(camel));
    const called = new Set(FIXTURE.calls.filter((entry) => entry.module === module).map((entry) => camel(entry.function)));
    assert.deepEqual(called, functions, module);
    const own = Object.keys(found[module]).filter((key) => typeof found[module][key] === "function");
    assert.deepEqual(own.sort(), [...functions].sort(), module);
  }
  assert.throws(() => {
    found.chaos.fit = null;
  }, TypeError);
});

test("the constants are those of python", async () => {
  const { sensitivity, chaos } = await modules();
  assert.deepEqual(sensitivity.CLASSES, {
    sensitivity: [["high", 0.5], ["medium", 0.2], ["low", 0.1], ["negligible", 0]],
    uncertainty: [["high", 2], ["medium", 0.3], ["low", 0]],
  });
  assert.ok(Object.isFrozen(sensitivity.CLASSES.sensitivity));
  assert.equal(chaos.MAX_TERMS, 20000);
  assert.equal(chaos.POINTS_PER_TERM, 2);
  assert.equal(chaos.RANK_TOLERANCE, 1e-10);
});

test("every call of the fixture gives the bits and the errors of python", async () => {
  const found = await modules();
  const failures = [];
  let errors = 0;
  for (const entry of FIXTURE.calls) {
    const label = `${entry.module}.${entry.function} ${entry.name}`;
    let result;
    try {
      result = run(found, entry);
    } catch (error) {
      const kind =
        error instanceof SensitivityError || error instanceof ChaosError
          ? error.kind
          : error instanceof TypeError
            ? "TypeError"
            : null;
      if (!entry.error) {
        failures.push(`${label}: threw ${error}`);
      } else if (kind !== entry.error.kind || error.message !== entry.error.message) {
        failures.push(`${label}: ${kind}: ${error.message} instead of ${entry.error.kind}: ${entry.error.message}`);
      } else {
        errors += 1;
      }
      continue;
    }
    if (entry.error) {
      failures.push(`${label}: no ${entry.error.kind}`);
      continue;
    }
    const diff = difference(canonical(result), canonical(fromFixture(entry.result)));
    if (diff) failures.push(`${label}${diff}`);
  }
  assert.deepEqual(failures, []);
  assert.equal(errors, FIXTURE.calls.filter((entry) => entry.error).length);
  assert.ok(errors >= 20, `${errors} errors`);
});

test("a fit gives its indices and a surrogate of its points", async () => {
  const { chaos } = await modules();
  const u = Array.from({ length: 60 }, (_, k) => [((k + 0.5) * Math.SQRT2) % 1, ((k + 0.5) * Math.sqrt(3)) % 1]);
  const y = u.map(([a, b]) => [1 / (1.5 - a * b), a]);
  const fit = chaos.fit(u, y, { degree: 4, parameters: ["a", "b"] });
  assert.deepEqual(fit.parameters, ["a", "b"]);
  assert.ok(fit.firstOrder[0] instanceof Float64Array);
  assert.equal(fit.secondOrder.length, 2);
  // the second element is the input a alone: all of its variance is a's
  assert.ok(Math.abs(fit.firstOrder[0][1] - 1) < 1e-12);
  const surrogate = chaos.predict(u, fit.multiIndices, fit.coefficients);
  assert.ok(Math.abs(surrogate[3][1] - u[3][0]) < 1e-12);
  assert.throws(() => chaos.fit(u, y, { threads: 2 }), { name: "TypeError", message: /unknown options threads/ });
  assert.throws(() => chaos.fit(u.slice(0, 3), y.slice(0, 3)), (error) => {
    assert.ok(error instanceof ChaosError);
    assert.equal(error.kind, "ValueError");
    assert.match(error.message, /^No degree of the basis is supported by 3 points/);
    return true;
  });
});

test("a seed of 64 bits crosses as a BigInt and the classes keep the order of the values", async () => {
  const { sensitivity } = await modules();
  const largest = sensitivity.sobolSequence(2, 4, { seed: 2n ** 64n - 1n });
  assert.equal(largest.length, 4);
  assert.throws(() => sensitivity.sobolSequence(2, 4, { seed: 2n ** 64n }), RangeError);
  assert.deepEqual(sensitivity.classify([0.6, -0.15, NaN]), ["high", "low", null]);
  assert.deepEqual(sensitivity.classificationSymbols([-0.3, 2.5], { kind: "uncertainty" }), ["<**>", "<***>"]);
});
