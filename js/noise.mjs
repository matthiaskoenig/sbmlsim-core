// The prediction band of the observations of a fitted error model in a JavaScript host (since
// 0.82.0): the kernel `prediction_band` of the crate `sbmlsim-stats` (`crates/stats/src/noise.rs`),
// operation by operation, on the functions of `mathlib.wasm`, which the panel endpoint loads
// anyway. A page which has the compiler has the kernel itself, `stats.predictionBand`; the panel
// endpoint of a bundle loads no compiler, so it runs this mirror, which gives the same bits
// (`js/test/noise.test.mjs` holds it to the kernel).
//
// Plain ECMAScript without dependencies and without APIs of Node, so it runs in browsers as well:
//
//   import { createNoiseMath, predictionBand } from "./noise.mjs";
//   const math = await createNoiseMath(mathlibWasm); // a WebAssembly.Module or bytes
//   const [low, high] = predictionBand({ kind: "log", s: 0.3 }, rows, [0.05, 0.95], math);
//
// The draw `d` gives the value `f` of an observable at a time; its observation follows the
// error model of its group (`additive` `N(f, a^2)`, `proportional` `N(f, (b f)^2)`, `combined`
// `N(f, a^2 + (b f)^2)`, `log` `ln y ~ N(ln f, s^2)`) and the band is the quantiles of the
// mixture over the draws: the roots of its distribution function, Newton's steps inside the
// bracket of the smallest and the largest quantile of the members, bisections where a step leaves
// it. A value which is no finite number (`null` of a draw which did not integrate) and, for
// `log`, one which is not positive is no member; a time without a member is `null`.

/** The kinds of an error model, `ErrorModel.kind` of sbmlsim. */
export const NOISE_KINDS = ["additive", "proportional", "combined", "log"];

/** The parameters every kind reads. */
const ROLES = { additive: ["a"], proportional: ["b"], combined: ["a", "b"], log: ["s"] };

/** `1 / sqrt(2 pi)`, the constant of the kernel. */
const INV_SQRT_2PI = 0.3989422804014327;

/**
 * The functions of `mathlib.wasm` the kernel computes with, the ones every model calls.
 *
 * @param {WebAssembly.Module | BufferSource} mathlib `mathlib.wasm`, which imports nothing
 * @returns {Promise<{exp: Function, log: Function, cdf: Function, ppf: Function}>}
 */
export async function createNoiseMath(mathlib) {
  const instance =
    mathlib instanceof WebAssembly.Module
      ? await WebAssembly.instantiate(mathlib, {})
      : (await WebAssembly.instantiate(mathlib, {})).instance;
  const e = instance.exports;
  return { exp: e.math_exp, log: e.math_log, cdf: e.math_normal_cdf, ppf: e.math_normal_ppf };
}

/**
 * Checks the noise of an observation, `{kind, a, b, s}`: a kind of `NOISE_KINDS` and every
 * parameter of the kind a finite number which is not negative. Throws an `Error` naming it.
 */
export function checkNoise(noise) {
  const roles = ROLES[noise?.kind];
  if (roles === undefined) {
    throw new Error(`The kind of an error model is one of ${JSON.stringify(NOISE_KINDS)}, not '${noise?.kind}'.`);
  }
  for (const role of roles) {
    const value = noise[role];
    if (!(typeof value === "number" && Number.isFinite(value) && value >= 0)) {
      throw new Error(`The parameter '${role}' of an error model is finite and not negative, not ${value}.`);
    }
  }
}

/**
 * `sqrt(x^2 + y^2)` without its overflow and underflow, `hypot` of the crate (`Math.hypot` is not
 * the same bits as Rust).
 */
function hypot(x, y) {
  const ax = Math.abs(x);
  const ay = Math.abs(y);
  const large = ax >= ay ? ax : ay;
  const small = ax >= ay ? ay : ax;
  if (large === 0) return 0;
  const r = small / large;
  return large * Math.sqrt(1 + r * r);
}

/** The location and the scale of the observation of a value, `null` for no member. */
function member(noise, f, math) {
  if (typeof f !== "number" || !Number.isFinite(f)) return null;
  switch (noise.kind) {
    case "additive":
      return [f, noise.a];
    case "proportional":
      return [f, noise.b * Math.abs(f)];
    case "combined":
      return [f, hypot(noise.a, noise.b * f)];
    default:
      return f > 0 ? [math.log(f), noise.s] : null;
  }
}

/** The distribution function and the density of the mixture at `z`. */
function mixtureAt(members, z, math) {
  let cdf = 0;
  let pdf = 0;
  for (const [location, scale] of members) {
    if (scale > 0) {
      const u = (z - location) / scale;
      cdf += math.cdf(u);
      pdf += (math.exp(-0.5 * u * u) * INV_SQRT_2PI) / scale;
    } else if (z >= location) {
      cdf += 1;
    }
  }
  const n = members.length;
  return [cdf / n, pdf / n];
}

/**
 * The quantile `q` in `(0, 1)` of the mixture of normal members `[location, scale]` with equal
 * weights, `NaN` without members; `mixture_quantile` of the crate, step by step.
 */
export function mixtureQuantile(members, q, math) {
  if (members.length === 0) return NaN;
  const zq = math.ppf(q);
  let lo = Infinity;
  let hi = -Infinity;
  for (const [location, scale] of members) {
    const quantile = location + scale * zq;
    if (quantile < lo) lo = quantile;
    if (quantile > hi) hi = quantile;
  }
  if (lo >= hi) return lo;
  const tolerance = 4 * Number.EPSILON * Math.max(Math.abs(lo), Math.abs(hi));
  let step = hi - lo;
  let z = lo + 0.5 * (hi - lo);
  for (let k = 0; k < 200; k += 1) {
    const [cdf, pdf] = mixtureAt(members, z, math);
    const g = cdf - q;
    if (g === 0) return z;
    if (g < 0) lo = z;
    else hi = z;
    if (hi - lo <= tolerance) return hi;
    const newton = z - g / pdf;
    let next = lo + 0.5 * (hi - lo);
    if (pdf > 0 && newton > lo && newton < hi && Math.abs(newton - z) <= 0.5 * step) {
      next = newton;
      if (Math.abs(newton - z) < tolerance) {
        // a step of the tolerance towards the root, inside the bracket
        const towards = g < 0 ? z + tolerance : z - tolerance;
        if (towards > lo && towards < hi) next = towards;
      }
    }
    step = Math.abs(next - z);
    z = next;
  }
  return hi;
}

/**
 * The prediction band of the observations of draws, `prediction_band` of the crate.
 *
 * @param {{kind: string, a?: number, b?: number, s?: number}} noise the noise of an observation
 * @param {Array<ArrayLike<number | null>>} rows the values of every draw, each of the same times
 * @param {number[]} probabilities the probabilities of the quantiles, each in `(0, 1)`
 * @param {object} math the functions of `createNoiseMath`
 * @returns {Array<Array<number | null>>} the quantiles of every probability at every time, `null`
 *   at a time without a member
 */
export function predictionBand(noise, rows, probabilities, math) {
  checkNoise(noise);
  for (const q of probabilities) {
    if (!(q > 0 && q < 1)) throw new Error(`The probability of a quantile of a prediction band is in (0, 1), not ${q}.`);
  }
  const times = rows.length === 0 ? 0 : rows[0].length;
  if (rows.some((row) => row.length !== times)) {
    throw new Error(`The rows of the draws of a prediction band have other lengths than ${times}.`);
  }
  const band = probabilities.map(() => new Array(times));
  const members = [];
  for (let t = 0; t < times; t += 1) {
    members.length = 0;
    for (const row of rows) {
      const one = member(noise, row[t], math);
      if (one !== null) members.push(one);
    }
    probabilities.forEach((q, k) => {
      const root = mixtureQuantile(members, q, math);
      const value = noise.kind === "log" ? math.exp(root) : root;
      band[k][t] = Number.isNaN(value) ? null : value;
    });
  }
  return band;
}
