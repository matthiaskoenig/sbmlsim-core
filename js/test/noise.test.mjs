// The prediction band of a fitted error model in a JavaScript host (`noise.mjs`): the mirror of
// the kernel `prediction_band` of the crate `sbmlsim-stats` on the functions of `mathlib.wasm`,
// which the panel endpoint answers its prediction bands with.
//
// The decisive check is that the mirror gives the bits of the kernel, which python runs natively
// (`sbmlsim_core.stats.prediction_band`) and a page with a compiler runs in `compiler.wasm`
// (`stats.predictionBand`): random problems of every kind, with draws which did not integrate and
// values which are not positive, run through both.

import assert from "node:assert/strict";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { createNoiseMath, mixtureQuantile, predictionBand } from "../noise.mjs";
import { createStats } from "../stats.mjs";
import { compilerWasm, runtimeBytes } from "./helpers.mjs";

let statsPromise = null;
let mathPromise = null;

/** The statistics of the `compiler.wasm` of the runtime, created once. */
function statsOf() {
  statsPromise ??= createCompiler({ compiler: compilerWasm() }).then((compiler) => createStats({ compiler }));
  return statsPromise;
}

/** The functions of the `mathlib.wasm` of the runtime, created once. */
function mathOf() {
  mathPromise ??= createNoiseMath(runtimeBytes().mathlib);
  return mathPromise;
}

/** A stream of uniform doubles of a seed (xorshift), the same on every run. */
function uniforms(seed) {
  let state = BigInt(seed) | 1n;
  return () => {
    state ^= (state << 13n) & 0xffffffffffffffffn;
    state ^= state >> 7n;
    state ^= (state << 17n) & 0xffffffffffffffffn;
    return Number(state >> 11n) / 2 ** 53;
  };
}

/** The bits of a double, `null` for `NaN` as the mirror answers it. */
const bitsOf = (value) =>
  value === null || Number.isNaN(value) ? null : new BigUint64Array(new Float64Array([value]).buffer)[0];

test("the mirror gives the bits of the kernel for every kind", async () => {
  const stats = await statsOf();
  const math = await mathOf();
  const random = uniforms(20261211);
  const kinds = ["additive", "proportional", "combined", "log"];
  for (let problem = 0; problem < 80; problem += 1) {
    const kind = kinds[problem % kinds.length];
    const draws = 1 + Math.floor(random() * 40);
    const times = 1 + Math.floor(random() * 12);
    const scale = 10 ** (6 * random() - 3);
    const rows = Array.from({ length: draws }, () =>
      Array.from({ length: times }, () => {
        const u = random();
        if (u < 0.05) return null; // a draw which did not integrate
        if (u < 0.1) return 0; // a value which is not positive, a point mass or no member
        return scale * (random() < 0.1 ? -random() : 0.2 + 2 * random());
      }),
    );
    const noise = { kind, a: scale * random(), b: random(), s: 0.05 + random() };
    const probabilities = [0.025, 0.05 + 0.4 * random(), 0.975];
    const found = predictionBand(noise, rows, probabilities, math);
    const values = rows.map((row) => row.map((value) => (value === null ? NaN : value)));
    const expected = stats.predictionBand(values, kind, probabilities, { a: noise.a, b: noise.b, s: noise.s });
    for (let k = 0; k < probabilities.length; k += 1) {
      assert.deepEqual(
        found[k].map(bitsOf),
        Array.from(expected[k], bitsOf),
        `${kind}, problem ${problem}, the quantile ${probabilities[k]}`,
      );
    }
  }
});

test("one draw is the quantile of its noise", async () => {
  const math = await mathOf();
  const z = math.ppf(0.975);
  const f = 3;
  const cases = [
    [{ kind: "additive", a: 0.5 }, f - z * 0.5, f + z * 0.5],
    [{ kind: "proportional", b: 0.2 }, f - z * 0.2 * f, f + z * 0.2 * f],
    [{ kind: "combined", a: 0.5, b: 0.2 }, f - z * Math.sqrt(0.25 + 0.36), f + z * Math.sqrt(0.25 + 0.36)],
    [{ kind: "log", s: 0.3 }, f * Math.exp(-z * 0.3), f * Math.exp(z * 0.3)],
  ];
  for (const [noise, low, high] of cases) {
    const [[lower], [upper]] = predictionBand(noise, [[f]], [0.025, 0.975], math);
    assert.ok(Math.abs(lower - low) <= 1e-14 * Math.abs(low), `${noise.kind}: ${lower} != ${low}`);
    assert.ok(Math.abs(upper - high) <= 1e-14 * Math.abs(high), `${noise.kind}: ${upper} != ${high}`);
  }
});

test("a narrow member does not stall the root, and rows of other lengths are refused", async () => {
  const math = await mathOf();
  const noise = { kind: "proportional", b: 1 };
  const [[narrow]] = predictionBand(noise, [[-1], [1e-17], [1], [1], [1]], [0.5], math);
  const [[point]] = predictionBand(noise, [[-1], [0], [1], [1], [1]], [0.5], math);
  assert.ok(Math.abs(narrow - point) <= 1e-12 * Math.abs(point), `${narrow} != ${point}`);
  assert.throws(() => predictionBand(noise, [[1, 2], [1]], [0.5], math), /other lengths than 2/);
});

test("a time without a member has no band, and a mixture without members no quantile", async () => {
  const math = await mathOf();
  const [low, high] = predictionBand({ kind: "log", s: 0.3 }, [[0, 1], [null, 2]], [0.05, 0.95], math);
  assert.equal(low[0], null);
  assert.equal(high[0], null);
  assert.ok(low[1] > 0 && high[1] > low[1]);
  assert.ok(Number.isNaN(mixtureQuantile([], 0.5, math)));
});

test("the noise and the probabilities are checked", async () => {
  const math = await mathOf();
  assert.throws(() => predictionBand({ kind: "poisson" }, [[1]], [0.5], math), /The kind of an error model is one of/);
  assert.throws(() => predictionBand({ kind: "log", s: -1 }, [[1]], [0.5], math), /'s' of an error model is finite/);
  assert.throws(() => predictionBand({ kind: "combined", a: 1 }, [[1]], [0.5], math), /'b' of an error model/);
  assert.throws(() => predictionBand({ kind: "additive", a: 1 }, [[1]], [1], math), /in \(0, 1\)/);
});
