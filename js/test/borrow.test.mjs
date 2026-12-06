// The values of a result without a copy: a view of the memory of the engine (`borrow`), a copy
// into an array of the caller (`into`), and the generation which says when a view went stale.

import assert from "node:assert/strict";
import { test } from "node:test";

import { EngineError } from "../loader.mjs";
import { DECAY, loaderRuntime, readModel, request } from "./helpers.mjs";

/** An instance of the decay model and a request of `n` output times. */
async function instanceOf(n = 11) {
  const runtime = await loaderRuntime();
  const { wasm, json } = readModel(DECAY);
  const instance = await runtime.instantiate(wasm, json);
  const times = Array.from({ length: n }, (_, i) => (10 * i) / (n - 1));
  return { instance, req: request({ selections: ["time", "y"], output: { times } }) };
}

test("a borrowed result is the copied one, number for number", async () => {
  const { instance, req } = await instanceOf();
  const copied = instance.simulate(req);
  const borrowed = instance.simulate(req, { borrow: true });
  assert.deepEqual(borrowed.columns, copied.columns);
  assert.equal(borrowed.nRows, copied.nRows);
  assert.equal(borrowed.values.length, copied.values.length);
  for (let i = 0; i < copied.values.length; i += 1) {
    assert.equal(borrowed.values[i], copied.values[i]);
  }
});

test("a borrowed result is a view of the memory of the engine", async () => {
  const { instance, req } = await instanceOf();
  const borrowed = instance.simulate(req, { borrow: true });
  assert.equal(borrowed.values.buffer, instance.memory.buffer);
  assert.equal(borrowed.borrowed, true);
  assert.equal(borrowed.generation, instance.generation);
  assert.equal(borrowed.valid(), true);
  // a copied result owns its values and is valid whatever runs after it
  const copied = instance.simulate(req);
  assert.notEqual(copied.values.buffer, instance.memory.buffer);
  // a result of values of its own is the table of 0.70, without the fields of a view
  assert.deepEqual(Object.keys(copied), ["columns", "nRows", "values"]);
});

test("the next call of the engine makes a borrowed result stale", async () => {
  const { instance, req } = await instanceOf();
  const borrowed = instance.simulate(req, { borrow: true });
  assert.equal(borrowed.valid(), true);
  instance.simulate(req);
  assert.equal(borrowed.valid(), false);
  assert.throws(() => borrowed.copy(), /stale/);
});

test("a borrowed result is copied while it is valid", async () => {
  const { instance, req } = await instanceOf();
  const borrowed = instance.simulate(req, { borrow: true });
  const own = borrowed.copy();
  assert.notEqual(own.buffer, instance.memory.buffer);
  instance.simulate(req);
  // the copy is the caller's and outlives the call which made the view stale
  assert.equal(own.length, borrowed.values.length);
  assert.equal(own[1], instance.simulate(req).values[1]);
});

test("the values of a result are read into an array of the caller", async () => {
  const { instance, req } = await instanceOf();
  const copied = instance.simulate(req);
  const target = new Float64Array(copied.values.length);
  const result = instance.simulate(req, { into: target });
  assert.equal(result.values, target);
  assert.deepEqual(Object.keys(result), ["columns", "nRows", "values"]);
  for (let i = 0; i < copied.values.length; i += 1) {
    assert.equal(target[i], copied.values[i]);
  }
  // the same array is filled again by the next call
  target.fill(0);
  instance.simulate(req, { into: target });
  assert.equal(target[1], copied.values[1]);
});

test("an array which is too small for the result is refused", async () => {
  const { instance, req } = await instanceOf();
  const n = instance.simulate(req).values.length;
  assert.throws(
    () => instance.simulate(req, { into: new Float64Array(n - 1) }),
    (error) => error instanceof EngineError && /does not hold/.test(error.message),
  );
  // an array which is larger is filled from the start and the rest is left
  const target = new Float64Array(n + 2).fill(-1);
  const result = instance.simulate(req, { into: target });
  assert.equal(result.values.length, n);
  assert.equal(result.values.buffer, target.buffer);
  assert.equal(target[n], -1);
});

test("borrow and into together are refused", async () => {
  const { instance, req } = await instanceOf();
  assert.throws(() => instance.simulate(req, { borrow: true, into: new Float64Array(4) }), /borrow/);
});

test("the generation of an instance counts its calls", async () => {
  const { instance, req } = await instanceOf();
  const before = instance.generation;
  instance.simulate(req);
  assert.equal(instance.generation, before + 1);
  // a failed call counts as well, it overwrote the output
  assert.throws(() => instance.simulate(request({ selections: ["nope"] })), EngineError);
  assert.equal(instance.generation, before + 2);
});

test("an error of the engine is the error of a borrowed call too", async () => {
  const { instance } = await instanceOf();
  assert.throws(
    () => instance.simulate(request({ selections: ["nope"] }), { borrow: true }),
    EngineError,
  );
});

test("a result of many rows is borrowed as a view of the memory", async () => {
  const { instance, req } = await instanceOf(2001);
  const borrowed = instance.simulate(req, { borrow: true });
  assert.equal(borrowed.values.length, 2001 * borrowed.columns.length);
  assert.equal(borrowed.values.buffer, instance.memory.buffer);
  const copied = borrowed.copy();
  const again = instance.simulate(req);
  assert.equal(copied.length, again.values.length);
  for (let i = 0; i < copied.length; i += 1) assert.equal(copied[i], again.values[i]);
});
