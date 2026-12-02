// The summaries of a sample of a population panel in a page: the box of a sample (`boxStats`,
// the `BoxStats` of the mark `box` of `figure/1`) and its histogram (`histogram`, the mark
// `histogram`), as `box_stats` and `histogram` of `sbmlsim.sensitivity.plots` compute them, by
// their bits:
//
// - the box is the first to the third quartile with the median, each `numpy.percentile` of the
//   linear method (`percentile`); a whisker is the last value within `whis` interquartile ranges
//   of its quartile, the quartile itself when there is none, and the outliers are the values
//   beyond the whiskers, in the order of the sample;
// - the histogram has `bins` bins of equal width over the range of the sample, the edges of
//   `numpy.linspace` (a range of 0 widened by 0.5 on both sides), a value in the bin `i` when
//   `edges[i] <= v < edges[i + 1]` and the last bin closed, which `numpy.histogram` counts with
//   an estimated index corrected by the edges, copied here.
//
// Values which are not finite are left out, and a sample without a finite value has no summary
// (`null`). The percentile of the band of an uncertainty (`panels.mjs`) is another one, the band
// of the Rust core, and stays as it is.

/** The length of the whiskers in interquartile ranges, `WHISKERS` of sbmlsim. */
export const WHISKERS = 1.5;

/** The number of bins of a histogram, `DEFAULT_BINS` of sbmlsim. */
export const DEFAULT_BINS = 20;

/** The finite values of a sample (an array or a typed array) in its order. */
function finite(values) {
  const kept = [];
  for (const value of values) if (Number.isFinite(value)) kept.push(value);
  return kept;
}

/**
 * The percentile `q` (0 to 100) of a sorted sample of finite values, `numpy.percentile` of the
 * method "linear" by its bits: the virtual index `at = (n - 1) * q / 100` between the
 * neighbours `a = sorted[floor(at)]` and `b = sorted[floor(at) + 1]` with the weight
 * `t = at - floor(at)`, both the last value from the last index on (where numpy's weight is
 * `at + 1`), and numpy's `_lerp`, `a + (b - a) * t` below a weight of 0.5 and
 * `b - (b - a) * (1 - t)` from it on.
 *
 * @param {ArrayLike<number>} sorted the sample, sorted, at least one value.
 * @param {number} q the percentile.
 * @returns {number} the percentile.
 */
export function percentile(sorted, q) {
  const n = sorted.length;
  const at = (q / 100) * (n - 1);
  let low;
  let high;
  let t;
  if (at >= n - 1) {
    // numpy takes the last value as both neighbours, at the index -1, and its weight from it
    low = n - 1;
    high = n - 1;
    t = at - -1;
  } else {
    low = Math.floor(at);
    high = low + 1;
    t = at - low;
  }
  const a = sorted[low];
  const b = sorted[high];
  const difference = b - a;
  return t >= 0.5 ? b - difference * (1 - t) : a + difference * t;
}

/**
 * The statistics of the box of a sample, `box_stats` of `sbmlsim.sensitivity.plots`.
 *
 * @param {ArrayLike<number> & Iterable<number>} values the sample; values which are not finite
 *   are left out.
 * @param {number} [whis] the length of the whiskers in interquartile ranges.
 * @returns {{low_whisker: number, q1: number, median: number, q3: number, high_whisker: number,
 *   outliers: number[]} | null} the `BoxStats` of the mark `box`, `null` without a finite value.
 */
export function boxStats(values, whis = WHISKERS) {
  const x = finite(values);
  if (x.length === 0) return null;
  const sorted = Float64Array.from(x).sort();
  const q1 = percentile(sorted, 25);
  const median = percentile(sorted, 50);
  const q3 = percentile(sorted, 75);
  const iqr = q3 - q1;
  const low = q1 - whis * iqr;
  const high = q3 + whis * iqr;
  // the extremes within the whiskers as numpy reduces them, an equal value later in the sample
  // taking the place of an earlier one; python's `max(q3, m)` keeps `q3` unless `m > q3`
  let insideHigh = null;
  let insideLow = null;
  for (const v of x) {
    if (v <= high && (insideHigh === null || v >= insideHigh)) insideHigh = v;
    if (v >= low && (insideLow === null || v <= insideLow)) insideLow = v;
  }
  const highWhisker = insideHigh !== null && insideHigh > q3 ? insideHigh : q3;
  const lowWhisker = insideLow !== null && insideLow < q1 ? insideLow : q1;
  return {
    low_whisker: lowWhisker,
    q1,
    median,
    q3,
    high_whisker: highWhisker,
    outliers: x.filter((v) => v < lowWhisker || v > highWhisker),
  };
}

/**
 * The histogram of a sample, `histogram` of `sbmlsim.sensitivity.plots` (`numpy.histogram`).
 *
 * @param {ArrayLike<number> & Iterable<number>} values the sample; values which are not finite
 *   are left out.
 * @param {number} [bins] the number of bins, a positive integer.
 * @returns {{edges: number[], counts: number[]} | null} the `bins + 1` edges and the `bins`
 *   counts of the mark `histogram`, `null` without a finite value.
 */
export function histogram(values, bins = DEFAULT_BINS) {
  if (!Number.isInteger(bins) || bins < 1) {
    throw new TypeError(`the number of bins is a positive integer, not ${String(bins)}`);
  }
  const x = finite(values);
  if (x.length === 0) return null;
  let first = x[0];
  let last = x[0];
  // the extremes as numpy reduces them, an equal value later in the sample taking the place of
  // an earlier one
  for (const v of x) {
    if (v <= first) first = v;
    if (v >= last) last = v;
  }
  if (first === last) {
    first -= 0.5;
    last += 0.5;
  }
  // numpy.linspace(first, last, bins + 1): `i * step + first`, through `i / bins` for a step
  // which is 0 (denormal), and the last edge `last` itself
  const delta = last - first;
  const step = delta / bins;
  const edges = new Array(bins + 1);
  for (let i = 0; i < bins; i++) edges[i] = step === 0 ? (i / bins) * delta + first : i * step + first;
  edges[bins] = last;
  const counts = new Array(bins).fill(0);
  for (const v of x) {
    // numpy's estimate of the index, then corrected by the edges within a unit in the last place
    let index = Math.trunc(((v - first) / delta) * bins);
    if (index === bins) index -= 1;
    if (v < edges[index]) index -= 1;
    if (v >= edges[index + 1] && index !== bins - 1) index += 1;
    counts[index] += 1;
  }
  return { edges, counts };
}
