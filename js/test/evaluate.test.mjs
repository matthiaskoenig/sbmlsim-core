// The one evaluator of the trees of the panel endpoint (`evaluate` of `panels.mjs`): the constants
// and conditions of a form, the formulas of a binding of a live figure and the scalars of a
// population panel, with the reductions `at`, `max`, `min`, `loglinear_intercept` and
// `loglinear_slope` of the curves of a run.
//
// The decisive check is that a page computes a scalar of a population as sbmlsim computes it:
// `fixtures/population.json` holds the trees of `scalar_tree` of sbmlsim (the scalars of its toy
// population and the ICG classifier) and random trees, with the values `scalar_values` of sbmlsim
// gives for every patient of their scope (`fixtures/make_population.py`). A tree of the
// arithmetic, the comparisons, the logic, `piecewise`, `at`, `max` and `min` alone is compared by
// its bits (`Object.is`, so the sign of a zero counts and every NaN is the one NaN); a tree with a
// function (`fn`) or the power `^` within `FUNCTION_ULPS` units in the last place, since a page
// computes them with the math library of JavaScript and numpy with its own; and a tree with a
// log-linear line within the bound of its closed form, `(n*Stl - St*Sl) / (n*Stt - St*St)`,
// which cancels, so the few units in the last place of `Math.log` against `numpy.log` grow by the
// condition of the line, which a bound in units in the last place does not hold:
//
// - an intercept within a relative 1e-12, `|a - b| <= 1e-12 * max(|a|, |b|)`;
// - a slope within `|a - b| <= 1e-12 * max(|a|, |b|) + 1e-12 * max(|l|) / (t_last - t_first)`,
//   with `l` the logarithms and `t` the times of the rows of the window the line uses: the size of
//   the rounding noise of a slope, which is all a line of a constant curve has (its slope is 0
//   by its values and its noise of either sign, larger in hours than in minutes by the factor of
//   the times), and which no relative bound holds. The floor of a tree is the sum of the floors
//   of its slopes, each of which it reads at most negated or times a factor of a magnitude at
//   most 1, a flag of 1 or 0 (the case `loglinear_slope(C, 0, 20) * known_c` of the scope
//   `change`, whose flag `known_c` is 1.0).

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { FUNCTION_ULPS, evaluate } from "../panels.mjs";
import { ROOT } from "./helpers.mjs";

const FIXTURE = JSON.parse(readFileSync(path.join(ROOT, "js", "test", "fixtures", "population.json"), "utf8"));

/** The relative bound of a log-linear line against numpy, see the head of this file. */
const LOGLINEAR_RTOL = 1e-12;

/**
 * The absolute floor of the slopes of a tree at a scope, see the head of this file: per slope
 * `1e-12 * max(|l|) / (t_last - t_first)` over the rows of its window whose value is positive and
 * finite, 0 for a line of fewer than 3 such rows or of one time.
 */
function slopeFloor(tree, scope) {
  if (!Array.isArray(tree)) return 0;
  if (tree[0] !== "loglinear_slope") return tree.slice(1).reduce((sum, part) => sum + slopeFloor(part, scope), 0);
  const [, x, t0, t1] = tree;
  const used = [];
  scope.times.forEach((t, row) => {
    if (!(t0 <= t && t <= t1)) return;
    const value = evaluate(x, { ...scope, row });
    if (Number.isFinite(value) && value > 0) used.push([t, Math.abs(Math.log(value))]);
  });
  const span = used.length < 3 ? 0 : used[used.length - 1][0] - used[0][0];
  return span > 0 ? (LOGLINEAR_RTOL * Math.max(...used.map(([, l]) => l))) / span : 0;
}

/** A value of the fixture with its tagged non-finite doubles as numbers; `null` stays `null`. */
function fromFixture(value) {
  if (Array.isArray(value)) return value.map(fromFixture);
  if (value !== null && typeof value === "object") {
    if (Object.keys(value).length === 1 && typeof value.$ === "string") return Number(value.$.replace("inf", "Infinity"));
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, fromFixture(item)]));
  }
  return value;
}

const SCOPES = fromFixture(FIXTURE.scopes);

/** The scope of `evaluate` of one patient of a scope of the fixture. */
function patientScope(scope, patient) {
  const of = (values) => Object.fromEntries(Object.entries(values).map(([key, items]) => [key, items[patient]]));
  return {
    state: scope.knobs,
    times: scope.times,
    known: scope.known,
    curves: of(scope.curves),
    draws: of(scope.draws),
    scalars: of(scope.scalars),
  };
}

/** Whether a tree has a node of one of the names. */
function hasNode(tree, names) {
  if (!Array.isArray(tree)) return false;
  return names.includes(tree[0]) || tree.slice(1).some((part) => hasNode(part, names));
}

test("every scalar of the fixture is the value of sbmlsim, by its bits or within its bound", () => {
  let compared = 0;
  for (const { name, scope, tree, result } of FIXTURE.evaluate) {
    const decoded = fromFixture(tree);
    const expected = fromFixture(result);
    const loglinear = hasNode(decoded, ["loglinear_intercept", "loglinear_slope"]);
    const functions = hasNode(decoded, ["fn", "^"]);
    expected.forEach((want, patient) => {
      const value = evaluate(decoded, patientScope(SCOPES[scope], patient));
      const where = `${name} patient ${patient}: ${value} for ${want}`;
      if (Object.is(value, want)) return;
      assert.ok(Number.isFinite(want) && Number.isFinite(value), where);
      assert.ok(loglinear || functions, where);
      const difference = Math.abs(value - want);
      if (loglinear) {
        const floor = slopeFloor(decoded, patientScope(SCOPES[scope], patient));
        assert.ok(difference <= LOGLINEAR_RTOL * Math.max(Math.abs(value), Math.abs(want)) + floor, `${where} (floor ${floor})`);
        return;
      }
      assert.ok(difference <= FUNCTION_ULPS * Number.EPSILON * Math.abs(want), where);
    });
    compared += expected.length;
  }
  assert.ok(compared > 3000, `${compared} values`);
});

test("the extremes ignore NaN, a row of NaN alone is NaN and a zero extreme is +0", () => {
  assert.ok(Number.isNaN(evaluate(["max", ["sel", "C"]], { curves: { C: [null, null] }, times: [0, 1], row: 0 })));
  assert.ok(Number.isNaN(evaluate(["min", ["sel", "C"]], { curves: { C: [null, null] }, times: [0, 1] })));
  const scope = { times: [0, 1, 2], curves: { C: [1, null, 3], Z: [-0, -0, -0], W: [-1, -0, 0] } };
  assert.equal(evaluate(["max", ["sel", "C"]], scope), 3);
  assert.equal(evaluate(["min", ["sel", "C"]], scope), 1);
  assert.ok(Object.is(evaluate(["max", ["sel", "Z"]], scope), 0));
  assert.ok(Object.is(evaluate(["min", ["sel", "Z"]], scope), 0));
  assert.ok(Object.is(evaluate(["max", ["sel", "W"]], scope), 0));
  assert.ok(Object.is(evaluate(["min", ["neg", ["sel", "W"]]], scope), 0));
});

test("at reads the last row of its time, the state after a change, and refuses another time", () => {
  const scope = { times: [0, 5, 5, 10], curves: { C: [1, 2, 3, 4] } };
  assert.equal(evaluate(["at", ["sel", "C"], 5], scope), 3);
  assert.equal(evaluate(["at", ["sel", "C"], 10], scope), 4);
  assert.throws(() => evaluate(["at", ["sel", "C"], 7], scope), /no output time/);
});

test("a log-linear line needs 3 positive finite rows in its window", () => {
  const times = [0, 2, 5, 10, 15, 20];
  const line = (name, C) => evaluate([name, ["sel", "C"], 2, 15], { times, curves: { C } });
  assert.ok(Number.isNaN(line("loglinear_slope", [9, 4, 2, 0, -1, 7])));
  assert.ok(Number.isNaN(line("loglinear_intercept", [9, 4, null, 1, 0, 7])));
  const slope = line("loglinear_slope", [9, 4, 2, 1, Infinity, 7]);
  assert.ok(Math.abs(slope - -0.16975032993304778) < 1e-15, `${slope}`);
  const decay = times.map((t) => 3 * Math.exp(-0.2 * t));
  assert.ok(Math.abs(line("loglinear_intercept", decay) - 3) < 1e-12);
  assert.ok(Math.abs(line("loglinear_slope", decay) - -0.2) < 1e-12);
});

test("the leaves read their maps and refuse a value the scope has not", () => {
  const scope = { state: { bw: 70 }, known: { crcl: 1 }, draws: { w: 2 }, scalars: { cmax: 4 } };
  assert.equal(evaluate(["+", ["*", ["knob", "bw"], ["draw", "w"]], ["-", ["scalar", "cmax"], ["known", "crcl"]]], scope), 143);
  assert.throws(() => evaluate(["knob", "age"], scope), /has no value/);
  assert.throws(() => evaluate(["known", "age"], scope), /has no value/);
  assert.throws(() => evaluate(["draw", "v"], scope), /has no value/);
  assert.throws(() => evaluate(["scalar", "auc"], scope), /has no value/);
  assert.throws(() => evaluate(["sel", "C"], { curves: { C: [1] } }), /outside of a reduction/);
  assert.throws(() => evaluate(["max", ["max", ["sel", "C"]]], { times: [0], curves: { C: [1] } }), /inside of a reduction/);
});

test("a reduction needs the times of its run, as the service raises for a run without rows", () => {
  for (const tree of [
    ["max", ["sel", "C"]],
    ["min", ["sel", "C"]],
    ["at", ["sel", "C"], 0],
    ["loglinear_slope", ["sel", "C"], 0, 1],
    ["loglinear_intercept", ["sel", "C"], 0, 1],
  ]) {
    assert.throws(() => evaluate(tree, { curves: { C: [1, 2] }, row: 0 }), /needs the times of its run/, tree[0]);
  }
});

test("the power is IEEE pow at its edges, as the service computes it on numbers and arrays", () => {
  const edges = [
    [-Infinity, 0.5, Infinity],
    [-0, 0.5, 0],
    [0, -1, Infinity],
    [-0, -1, -Infinity],
    [-2, 0.5, NaN],
    [NaN, 0, 1],
    [NaN, -0, 1],
    [1, NaN, 1],
    [-1, Infinity, 1],
    [-Infinity, -3, -0],
  ];
  for (const [a, b, power] of edges) assert.ok(Object.is(evaluate(["^", a, b], {}), power), `${a} ^ ${b}`);
});
