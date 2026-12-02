// The summaries of a sample of a population panel (`summary.mjs`): `boxStats` and `histogram` of a
// page give what `box_stats` and `histogram` of `sbmlsim.sensitivity.plots` give, by their bits.
//
// `fixtures/population.json` holds the summary cases of `fixtures/make_population.py`: random
// samples of 1 to 300 values, ties, constant samples (an interquartile range of 0, whose whiskers
// are the quartiles, and a range of 0, whose edges are numpy's `lo - 0.5 .. hi + 0.5`), a single
// value, samples with `NaN` and infinities, which are left out, and values on the edges of the
// bins, each with the box of every length of the whiskers and the histogram of 1, 3, 7, 20 and 100
// bins. Every number is compared with `Object.is`, so the sign of a zero counts, and the outliers
// in their order.
//
// The band of an uncertainty of `panels.mjs` keeps its own percentile and its bits; its fixtures
// are the tests of `panels.test.mjs`.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { DEFAULT_BINS, WHISKERS, boxStats, histogram, percentile } from "../summary.mjs";
import { ROOT } from "./helpers.mjs";

const FIXTURE = JSON.parse(readFileSync(path.join(ROOT, "js", "test", "fixtures", "population.json"), "utf8"));

/** A value of the fixture with its tagged non-finite doubles as numbers. */
function fromFixture(value) {
  if (Array.isArray(value)) return value.map(fromFixture);
  if (value !== null && typeof value === "object") {
    if ("$" in value) return { nan: Number.NaN, inf: Infinity, "-inf": -Infinity }[value.$];
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, fromFixture(item)]));
  }
  return value;
}

/** Asserts that two results are equal, every number by `Object.is`. */
function sameBits(actual, expected, where) {
  if (expected === null || typeof expected !== "object") {
    assert.ok(Object.is(actual, expected), `${where}: ${actual} is not ${expected}`);
    return;
  }
  assert.equal(typeof actual, "object", where);
  assert.notEqual(actual, null, where);
  assert.deepEqual(Object.keys(actual).sort(), Object.keys(expected).sort(), where);
  for (const key of Object.keys(expected)) {
    if (Array.isArray(expected[key])) {
      assert.equal(actual[key].length, expected[key].length, `${where}.${key}`);
      expected[key].forEach((item, i) => sameBits(actual[key][i], item, `${where}.${key}[${i}]`));
    } else {
      sameBits(actual[key], expected[key], `${where}.${key}`);
    }
  }
}

const CASES = FIXTURE.summary.map(fromFixture);

test("the fixture has the summary cases of the review", () => {
  const names = CASES.map((c) => c.name);
  for (const name of ["constant", "single", "single/negative-zero", "non-finite", "non-finite/none-left", "empty"]) {
    assert.ok(names.includes(name), name);
  }
  assert.ok(CASES.some((c) => c.values.length >= 300));
  for (const c of CASES) assert.deepEqual(Object.keys(c.histogram), ["1", "3", "7", "20", "100"]);
});

test("boxStats gives the box of sbmlsim, by its bits", () => {
  let compared = 0;
  for (const { name, values, box } of CASES) {
    for (const [whis, expected] of Object.entries(box)) {
      sameBits(boxStats(values, Number(whis)), expected, `${name} whis ${whis}`);
      compared += 1;
    }
    sameBits(boxStats(values), box[String(WHISKERS)], `${name} default`);
  }
  assert.ok(compared > 250, `${compared} boxes`);
});

test("histogram gives the histogram of sbmlsim, by its bits", () => {
  let compared = 0;
  for (const { name, values, histogram: expectedBins } of CASES) {
    for (const [bins, expected] of Object.entries(expectedBins)) {
      sameBits(histogram(values, Number(bins)), expected, `${name} bins ${bins}`);
      compared += 1;
    }
    sameBits(histogram(values), expectedBins[String(DEFAULT_BINS)], `${name} default`);
  }
  assert.ok(compared > 300, `${compared} histograms`);
});

test("a constant sample has its whiskers at the quartiles and no outliers", () => {
  assert.deepEqual(boxStats([2.5, 2.5, 2.5]), {
    low_whisker: 2.5,
    q1: 2.5,
    median: 2.5,
    q3: 2.5,
    high_whisker: 2.5,
    outliers: [],
  });
  assert.deepEqual(boxStats([2.5, 2.5, 2.5, 2.5, 1, 9]).outliers, [1, 9]);
});

test("a range of 0 has numpy's edges lo - 0.5 .. hi + 0.5", () => {
  assert.deepEqual(histogram([3, 3, 3], 2), { edges: [2.5, 3, 3.5], counts: [0, 3] });
  assert.deepEqual(histogram([3], 1), { edges: [2.5, 3.5], counts: [1] });
});

test("the last bin is closed and the others are closed on the left", () => {
  assert.deepEqual(histogram([0, 1, 2, 3, 4], 4), { edges: [0, 1, 2, 3, 4], counts: [1, 1, 1, 2] });
});

test("a sample without a finite value has no summary", () => {
  for (const values of [[], [Number.NaN], [Infinity, -Infinity], new Float64Array([Number.NaN])]) {
    assert.equal(boxStats(values), null);
    assert.equal(histogram(values), null);
  }
});

test("a typed array and an array give the same summary", () => {
  const values = [5, 1, 4, 2, 8, Number.NaN, 3];
  assert.deepEqual(boxStats(new Float64Array(values)), boxStats(values));
  assert.deepEqual(histogram(new Float64Array(values), 3), histogram(values, 3));
});

test("the number of bins is a positive integer", () => {
  for (const bins of [0, -1, 2.5, Number.NaN, Infinity, "20"]) {
    assert.throws(() => histogram([1, 2, 3], bins), TypeError, String(bins));
  }
});

test("percentile is numpy's linear method, both branches of its interpolation", () => {
  // at 0.75 the weight is past 0.5, where numpy computes b - (b - a) * (1 - t)
  const sorted = [0.1, 0.7, 1.3, 2.9];
  assert.ok(Object.is(percentile(sorted, 25), 0.7 - (0.7 - 0.1) * (1 - 0.75)));
  assert.ok(Object.is(percentile(sorted, 75), 1.3 + (2.9 - 1.3) * 0.25));
  assert.ok(Object.is(percentile([-0], 50), -0));
  assert.ok(Object.is(percentile(sorted, 100), 2.9));
  assert.ok(Object.is(percentile(sorted, 0), 0.1));
});
