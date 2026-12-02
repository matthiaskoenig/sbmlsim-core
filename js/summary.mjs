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
//   an estimated index corrected by the edges, copied here; a range which holds too few doubles
//   for the bins (whose edges numpy refuses, they do not increase) or whose width overflows takes
//   the rule of a range of 0, the range widened by 0.5 on both sides (`widened`), where sbmlsim
//   does the same instead of numpy's error.
//
// Values which are not finite are left out and a negative zero is a zero (`value + 0`), as
// sbmlsim leaves them, so no summary depends on the order numpy partitions and reduces zeros of
// both signs in; a sample without a finite value has no summary (`null`). The percentile of the
// band of an uncertainty (`panels.mjs`) is another one, the band of the Rust core, and stays as
// it is.

/** The length of the whiskers in interquartile ranges, `WHISKERS` of sbmlsim. */
export const WHISKERS = 1.5;

/** The number of bins of a histogram, `DEFAULT_BINS` of sbmlsim. */
export const DEFAULT_BINS = 20;

/** The finite values of a sample (an array or a typed array) in its order, a negative zero +0. */
function finite(values) {
  const kept = [];
  for (const value of values) if (Number.isFinite(value)) kept.push(value + 0);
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
 * @param {number} q the percentile, 0 to 100.
 * @returns {number} the percentile.
 * @throws {RangeError} for a percentile outside of 0 to 100 and an empty sample, which numpy
 *   refuses (a `ValueError` and an `IndexError`).
 */
export function percentile(sorted, q) {
  if (!(q >= 0 && q <= 100)) {
    throw new RangeError(`percentiles must be in the range [0, 100], not ${String(q)}`);
  }
  const n = sorted.length;
  if (n === 0) throw new RangeError("the percentile of an empty sample");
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
  // the extremes within the whiskers; python's `max(q3, m)` keeps `q3` unless `m > q3`
  let insideHigh = null;
  let insideLow = null;
  for (const v of x) {
    if (v <= high && (insideHigh === null || v > insideHigh)) insideHigh = v;
    if (v >= low && (insideLow === null || v < insideLow)) insideLow = v;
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
  for (const v of x) {
    if (v < first) first = v;
    if (v > last) last = v;
  }
  const [lo, hi] = [first, last];
  if (first === last) {
    first -= 0.5;
    last += 0.5;
  }
  const edges = linspace(first, last, bins);
  if (!increasing(edges)) return widened(x, lo, hi, bins);
  const delta = last - first;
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

/**
 * The `bins + 1` edges of `numpy.linspace(first, last, bins + 1)`: `i * step + first`, through
 * `i / bins` for a step which is 0 (denormal), and the last edge `last` itself.
 */
function linspace(first, last, bins) {
  const delta = last - first;
  const step = delta / bins;
  const edges = new Array(bins + 1);
  for (let i = 0; i < bins; i++) edges[i] = step === 0 ? (i / bins) * delta + first : i * step + first;
  edges[bins] = last;
  return edges;
}

/** Whether edges are finite and increase strictly, which numpy needs of its edges. */
function increasing(edges) {
  for (let i = 0; i < edges.length; i++) {
    if (!Number.isFinite(edges[i])) return false;
    if (i > 0 && !(edges[i - 1] < edges[i])) return false;
  }
  return true;
}

/**
 * The histogram of a sample whose range numpy cannot cut into the bins, `_widened` of sbmlsim:
 * the range `lo .. hi` widened by 0.5 on both sides, as numpy widens a range of 0, cut by the
 * edges of `numpy.linspace`, a width which still overflows by `lo * ((bins - i) / bins) +
 * hi * (i / bins)`, which does not; a value counted in the bin of the last edge it reaches
 * (`numpy.searchsorted` of the inner edges, side right), the last bin closed.
 */
function widened(x, lo, hi, bins) {
  const low = lo - 0.5;
  const high = hi + 0.5;
  let edges;
  if (Number.isFinite(high - low)) {
    edges = linspace(low, high, bins);
  } else {
    edges = new Array(bins + 1);
    for (let i = 0; i < bins; i++) edges[i] = low * ((bins - i) / bins) + high * (i / bins);
    edges[bins] = high;
  }
  const counts = new Array(bins).fill(0);
  for (const v of x) {
    // the number of inner edges at most `v`, by bisection over the edges, which do not decrease
    let left = 1;
    let right = bins;
    while (left < right) {
      const middle = (left + right) >>> 1;
      if (edges[middle] <= v) left = middle + 1;
      else right = middle;
    }
    counts[left - 1] += 1;
  }
  return { edges, counts };
}
