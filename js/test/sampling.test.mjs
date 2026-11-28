// The sampling in the JavaScript host (`sampling.mjs`): every function of
// `sbmlsim_core.sampling` run by `compiler.wasm`.
//
// The decisive check is that a page gives what python gives, bit for bit, and the errors of
// python with their class and message: `fixtures/sampling.json` holds the calls of python built
// from the oracle fixtures of sbmlsim (`testdata/sampling`) with their results, which python
// computed natively (`fixtures/make_sampling.py`), and every call runs here through
// `compiler.wasm` with the arguments of JavaScript.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { SamplingError, createSampling } from "../sampling.mjs";
import { ROOT, compilerWasm } from "./helpers.mjs";

const FIXTURE = JSON.parse(
  readFileSync(path.join(ROOT, "js", "test", "fixtures", "sampling.json"), "utf8"),
);

let samplingPromise = null;

/** The sampling of the `compiler.wasm` of the runtime, created once. */
function samplingOf() {
  samplingPromise ??= createCompiler({ compiler: compilerWasm() }).then((compiler) =>
    createSampling({ compiler }),
  );
  return samplingPromise;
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

/** A name in camelCase of a name of python. */
function camel(name) {
  return name.replace(/_([a-z0-9])/g, (_, letter) => letter.toUpperCase());
}

/** A result as plain arrays, objects and numbers. */
function canonical(value) {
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

/** Runs a call of the fixture in JavaScript: the result, or the error thrown. */
function run(sampling, entry) {
  const args = fromFixture(entry.args);
  // an interval widened onto the integers is reported to `warn`, which python logs
  if (entry.function === "clip" && args.length === 3) args.push({ warn: null });
  return sampling[camel(entry.function)](...args);
}

test("every function of python is a function of the sampling", async () => {
  const sampling = await samplingOf();
  const functions = new Set(FIXTURE.functions.map(camel));
  assert.equal(functions.size, 14);
  assert.deepEqual(new Set(FIXTURE.calls.map((entry) => camel(entry.function))), functions);
  const own = Object.keys(sampling).filter((key) => typeof sampling[key] === "function");
  assert.deepEqual(own.sort(), [...functions].sort());
  assert.throws(() => {
    sampling.ppf = null;
  }, TypeError);
});

test("the constants are those of python", async () => {
  const sampling = await samplingOf();
  assert.equal(sampling.EPS, 1e-12);
  assert.equal(sampling.MAX_SIGMA, 26);
  assert.equal(sampling.DOMAIN, "domain");
  assert.equal(sampling.UNCERTAINTY_DIMENSION, "uncertainty");
  assert.deepEqual(sampling.ARGUMENTS, { normal: [2, 4], lognormal: [2, 4], uniform: [2] });
  assert.deepEqual(sampling.TYPES, ["Empirical", "Fixed", "LogNormal", "LogUniform", "Normal", "Truncated", "Uniform"]);
  assert.deepEqual(sampling.VALUE_SET_URL, {
    integer: "http://www.w3.org/2001/XMLSchema#integer",
    boolean: "http://www.w3.org/2001/XMLSchema#boolean",
  });
  assert.ok(Object.isFrozen(sampling.TYPES));
});

test("every call of the fixture gives the bits and the errors of python", async () => {
  const sampling = await samplingOf();
  const failures = [];
  let errors = 0;
  for (const entry of FIXTURE.calls) {
    const label = `${entry.name} ${entry.function}`;
    let result;
    try {
      result = run(sampling, entry);
    } catch (error) {
      const kind = error instanceof SamplingError ? error.kind : error instanceof TypeError ? "TypeError" : null;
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
    const found = difference(canonical(result), canonical(fromFixture(entry.result)));
    if (found) failures.push(`${label}${found}`);
  }
  assert.deepEqual(failures, []);
  assert.ok(errors > 50, `${errors} errors`);
  const kinds = new Set(FIXTURE.calls.filter((entry) => entry.error).map((entry) => entry.error.kind));
  assert.deepEqual([...kinds].sort(), ["OverflowError", "TypeError", "ValueError"]);
});

test("the domains of a model keep the order of sbmlsim", async () => {
  const sampling = await samplingOf();
  const sbml = readFileSync(path.join(ROOT, "testdata", "sampling", "models", "domains.xml"), "utf8");
  const domains = sampling.domains(sbml);
  assert.deepEqual(Object.keys(domains), ["a", "stage", "flag", "frac", "open", "V", "C"]);
  assert.deepEqual(domains.open, { lower: 1, upper: Infinity, values: "continuous" });
});

test("a widened interval is reported to warn", async () => {
  const sampling = await samplingOf();
  const domain = sampling.domain(0, 3, "integer");
  const messages = [];
  assert.deepEqual(sampling.clip(domain, 0.2, 2.6, { warn: (message) => messages.push(message) }), [0, 3]);
  assert.equal(messages.length, 1);
  assert.match(messages[0], /holds integral values only, so the interval \(0\.2, 2\.6\) is widened to \(0\.0, 3\.0\)/);
  assert.equal(sampling.clip(domain, 1.4), 1);
});

test("the values keep the shape of the probabilities and the distributions their infinities", async () => {
  const sampling = await samplingOf();
  const [values, unit] = sampling.ppf({ type: "Uniform", lower: 0, upper: 2 }, [[0.5, 0], [1, 0.25]]);
  assert.equal(unit, null);
  assert.ok(values.every((row) => row instanceof Float64Array));
  assert.deepEqual(values.map((row) => Array.from(row)), [[1, 0], [2, 0.5]]);
  const uniform = sampling.distributionFromFormula("uniform(-inf, inf)");
  assert.deepEqual(uniform, { type: "Uniform", lower: -Infinity, upper: Infinity, relative: null });
  assert.deepEqual(sampling.normalize(uniform), uniform);
  const [mg] = sampling.ppf({ type: "Normal", mean: null, sd: null, cv: 0.2 }, 0.5, { value: 2, unit: "mg" });
  assert.equal(mg, 2);
  assert.throws(() => sampling.ppf({ type: "Normal", mean: 1, sd: 0 }, [0.5]), (error) => {
    assert.ok(error instanceof SamplingError);
    assert.equal(error.kind, "ValueError");
    assert.equal(error.message, "Normal(mean=1.0, sd=0.0, cv=None) needs a positive standard deviation.");
    return true;
  });
});
