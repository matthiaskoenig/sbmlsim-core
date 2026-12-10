// The analyses of an open problem besides its fit: the identifiability at a point (the Fisher
// information and the profile likelihood) and the global sensitivity over the bounds. Here is
// what the page decides itself: the point the analyses read, the progress of a profile from its
// points and of a sensitivity from its batches, the live input of the `profiles` plot while the
// points come in, the requests of the forms and the rows of the tables. The engine runs them
// (`problem.profile`, `problem.fisher`, `problem.sensitivity` of the host).

/** The confidence levels a reader chooses from. */
export const LEVELS = [
  { value: 0.68, label: "68 %" },
  { value: 0.9, label: "90 %" },
  { value: 0.95, label: "95 %" },
  { value: 0.99, label: "99 %" },
];

/** The methods of the global sensitivity, with the default samples of the engine. */
export const METHODS = [
  { value: "sobol", label: "Sobol", samples: 512, unit: "base samples", hint: "d + 2 evaluations each" },
  { value: "morris", label: "Morris", samples: 64, unit: "trajectories", hint: "d + 1 evaluations each" },
];

/** The most points of a scan of a profile, the default of the engine. */
export const MAX_POINTS = 50;

/**
 * The point the identifiability reads: the best fit where a start found a finite objective,
 * else the nominal values of the estimated parameters.
 *
 * @param {{summary: object, result: object|null}} options
 * @returns {{source: "fit"|"nominal", x: number[], objective: number|null, run: number|null,
 *   stopped: boolean}}
 */
export function analysisPoint({ summary, result }) {
  const best = result?.best;
  if (best && Number.isFinite(best.objective)) {
    return { source: "fit", x: Array.from(best.x), objective: best.objective, run: best.index, stopped: Boolean(result.stopped) };
  }
  return { source: "nominal", x: summary.parameters.map(({ nominal }) => nominal), objective: null, run: null, stopped: false };
}

/** The coefficients of Wichura's AS 241 (PPND16). */
const CENTRAL = [
  [3.387132872796366608, 133.14166789178437745, 1971.5909503065514427, 13731.693765509461125, 45921.953931549871457, 67265.770927008700853, 33430.575583588128105, 2509.0809287301226727],
  [1, 42.313330701600911252, 687.1870074920579083, 5394.1960214247511077, 21213.794301586595867, 39307.89580009271061, 28729.085735721942674, 5226.495278852545925],
];
const INTERMEDIATE = [
  [1.42343711074968357734, 4.6303378461565452959, 5.7694972214606914055, 3.64784832476320460504, 1.27045825245236838258, 0.24178072517745061177, 0.0227238449892691845833, 7.7454501427834140764e-4],
  [1, 2.05319162663775882187, 1.6763848301838038494, 0.68976733498510000455, 0.14810397642748007459, 0.0151986665636164571966, 5.475938084995344946e-4, 1.05075007164441684324e-9],
];
const TAIL = [
  [6.6579046435011037772, 5.4637849111641143699, 1.7848265399172913358, 0.29656057182850489123, 0.026532189526576123093, 0.0012426609473880784386, 2.71155556874348757815e-5, 2.01033439929228813265e-7],
  [1, 0.59983220655588793769, 0.13692988092273580531, 0.0148753612908506148525, 7.868691311456132591e-4, 1.8463183175100546818e-5, 1.4215117583164458887e-7, 2.04426310338993978564e-15],
];

function rational([numerator, denominator], t) {
  const horner = (c) => c.reduceRight((sum, coefficient) => sum * t + coefficient, 0);
  return horner(numerator) / horner(denominator);
}

/** The quantile of the standard normal distribution at `p` in (0, 1), to about 1e-16. */
export function normalQuantile(p) {
  const q = p - 0.5;
  if (Math.abs(q) <= 0.425) return q * rational(CENTRAL, 0.180625 - q * q);
  let r = Math.sqrt(-Math.log(q < 0 ? p : 1 - p));
  const value = r <= 5 ? rational(INTERMEDIATE, r - 1.6) : rational(TAIL, (r -= 5));
  return q < 0 ? -value : value;
}

/** The rise of twice the objective which bounds the confidence region of a profile, the
 * chi-squared quantile of one degree of freedom at the level. */
export function profileDelta(level) {
  return normalQuantile((1 + level) / 2) ** 2;
}

const finite = (value) => (Number.isFinite(value) ? value : null);

const scanKey = (parameter, upwards) => `${parameter}\u0000${upwards ? "up" : "down"}`;

/**
 * The progress of a profile, which `takeProfilePoints` fills with the points of `onPoint`.
 *
 * @param {{parameters: string[], maxPoints: number}} options the profiled parameters and the
 *   most points of a scan
 */
export function createProfileProgress({ parameters, maxPoints }) {
  return { parameters: [...parameters], maxPoints, scans: 2 * parameters.length, scansDone: 0, counts: new Map(), ended: new Set(), points: [], fraction: 0 };
}

/**
 * Takes the points of a profile as they come in. A point which raised the scans done ended its
 * own scan (the walk reports the last point of a scan with the scan counted).
 */
export function takeProfilePoints(progress, points) {
  for (const { parameter, upwards, value, objective, converged, scansDone, scans } of points) {
    const key = scanKey(parameter, upwards);
    progress.points.push({ parameter, upwards, value, objective, converged });
    progress.counts.set(key, (progress.counts.get(key) ?? 0) + 1);
    if (scansDone > progress.scansDone) progress.ended.add(key);
    progress.scansDone = Math.max(progress.scansDone, scansDone);
    if (scans) progress.scans = scans;
  }
  return progress;
}

/**
 * The share of a profile done, from 0 to 1: every scan by its points of the most points, a scan
 * which ended as done, never less than the scans done and never less than before.
 */
export function profileFraction(progress) {
  if (progress.scans === 0) return 0;
  let filled = 0;
  for (const [key, count] of progress.counts) filled += progress.ended.has(key) ? 1 : Math.min(1, count / progress.maxPoints);
  const fraction = Math.min(1, Math.max(filled, progress.scansDone) / progress.scans);
  progress.fraction = Math.max(progress.fraction, fraction);
  return progress.fraction;
}

/**
 * The input of the `profiles` plot from the points so far: every profiled parameter with its
 * points by value and the point of the analysis between them, the threshold of the lowest
 * objective, as the engine gives them once the profile ended (without the intervals and the
 * classes, which only the whole profile gives).
 *
 * @param {object} options
 * @param {object} options.progress of `createProfileProgress`
 * @param {object} options.summary the summary of the problem, with the bounds of its parameters
 * @param {ArrayLike<number>} options.x the point of the profile
 * @param {number} options.minimum the objective at the point
 * @param {number} options.level the confidence level
 */
export function liveProfiles({ progress, summary, x, minimum, level }) {
  const index = new Map(summary.parameters.map(({ id }, k) => [id, k]));
  let lowest = minimum;
  const profiles = progress.parameters.map((parameter) => {
    const k = index.get(parameter);
    const { lower, upper } = summary.parameters[k];
    const own = progress.points.filter((point) => point.parameter === parameter);
    const points = [...own, { value: x[k], objective: minimum, converged: true }].sort((a, b) => a.value - b.value);
    for (const { objective } of own) if (Number.isFinite(objective)) lowest = Math.min(lowest, objective);
    return {
      parameter,
      values: points.map(({ value }) => value),
      objectives: points.map(({ objective }) => objective),
      converged: points.map(({ converged }) => converged),
      value: x[k],
      objective: minimum,
      lower,
      upper,
    };
  });
  return { threshold: lowest + profileDelta(level) / 2, minimum, level, profiles };
}

/** The share of a sensitivity done, from its last progress `{ done, total }`. */
export function sensitivityFraction(progress) {
  if (!progress || !(progress.total > 0)) return 0;
  return Math.min(1, progress.done / progress.total);
}

/** The settings of the forms of a new problem: every estimated parameter, 95 %, Sobol of the
 * objective, the defaults of the engine elsewhere. */
export function defaultAnalysisSettings(summary) {
  return {
    level: 0.95,
    profileParameters: summary.parameters.map(({ id }) => id),
    maxPoints: "",
    method: "sobol",
    samples: "",
    objective: true,
    observables: [],
  };
}

/** A whole number of at least 2 of a field, `undefined` for an empty one, `null` for a wrong one. */
function whole(text) {
  const trimmed = String(text ?? "").trim();
  if (trimmed === "") return undefined;
  const value = Number(trimmed);
  return Number.isInteger(value) && value >= 2 ? value : null;
}

/**
 * The options of `problem.profile` from the settings, with what is wrong by field.
 *
 * @returns {{options: object, errors: Record<string, string>}}
 */
export function profileRequest(settings, summary) {
  const errors = {};
  const known = new Set(summary.parameters.map(({ id }) => id));
  const parameters = summary.parameters.map(({ id }) => id).filter((id) => settings.profileParameters.includes(id) && known.has(id));
  if (parameters.length === 0) errors.profileParameters = "at least one parameter";
  const options = { parameters, alpha: settings.level };
  const maxPoints = whole(settings.maxPoints);
  if (maxPoints === null) errors.maxPoints = "a whole number of at least 2";
  else if (maxPoints !== undefined) options.maxPoints = maxPoints;
  return { options, errors };
}

/**
 * The options of `problem.sensitivity` from the settings, with what is wrong by field: the
 * observables in the order of the observable table of the summary.
 *
 * @returns {{options: object, errors: Record<string, string>}}
 */
export function sensitivityRequest(settings, summary = null) {
  const errors = {};
  const options = { method: settings.method };
  const samples = whole(settings.samples);
  options.objective = Boolean(settings.objective);
  // the observables in the order of their table, whatever the order they were chosen in
  const order = (summary?.tables?.observables?.rows ?? []).map(({ observableId }) => observableId);
  const rank = (id) => (order.includes(id) ? order.indexOf(id) : order.length);
  options.observables = [...settings.observables].sort((a, b) => rank(a) - rank(b));
  if (!options.objective && options.observables.length === 0) errors.outputs = "at least one output";
  if (samples === null) errors.samples = "a whole number of at least 2";
  else if (samples !== undefined) options.samples = samples;
  return { options, errors };
}

/**
 * The rows of the table of the Fisher information: the value, the standard error on the scale of
 * the fit and the interval of every parameter, and how well the data determine it: `determined`,
 * `wide` for an interval which passes a bound, `undetermined` for no standard error.
 *
 * @param {object} fisher the answer of `problem.fisher`
 * @param {{parameters: {id: string, lower: number, upper: number}[]}} summary the bounds
 */
export function fisherRows(fisher, summary) {
  const bounds = new Map(summary.parameters.map(({ id, lower, upper }) => [id, [lower, upper]]));
  return fisher.parameters.map((id, k) => {
    const error = finite(fisher.standardErrors[k]);
    // an interval which a log scale takes to infinity keeps its end
    const [lower = null, upper = null] = Array.from(fisher.intervals[k] ?? [], (end) => (Number.isNaN(end) ? null : end));
    const [low, high] = bounds.get(id) ?? [-Infinity, Infinity];
    let status = "determined";
    if (error === null || lower === null || upper === null) status = "undetermined";
    else if (lower < low || upper > high) status = "wide";
    return { id, value: fisher.x[k], scale: fisher.scales[k], error, lower, upper, status };
  });
}

/** How a profile says a parameter is identifiable: its label, as the plot says it, and the tone of its badge. */
export const IDENTIFIABILITY = {
  identifiable: { label: "identifiable", tone: "ok" },
  non_identifiable_lower: { label: "non-identifiable (lower)", tone: "warn" },
  non_identifiable_upper: { label: "non-identifiable (upper)", tone: "warn" },
  non_identifiable: { label: "non-identifiable", tone: "warn" },
  structural: { label: "structurally non-identifiable", tone: "danger" },
};

/** The rows of the table of the intervals of the profiles: the value at the point, the interval
 * (`null` for an end the profile does not reach) and the identifiability of every parameter. */
export function profileRows(answer) {
  return answer.profiles.map(({ parameter, value, interval, identifiability, values }) => ({
    id: parameter,
    value,
    lower: finite(interval?.[0] ?? null),
    upper: finite(interval?.[1] ?? null),
    identifiability,
    points: values.length,
  }));
}

/**
 * A figure of an analysis as the plot views show it, `{ key, title, spec, note, error }`: the
 * spec of the builder `builder` of `createFitPlots`, or the message of a figure which could not
 * be built.
 */
export function analysisFigure({ key, title, builder, input, fitPlots }) {
  const figure = { key, title, spec: null, note: null, error: null };
  try {
    return { ...figure, spec: fitPlots[builder](input) };
  } catch (error) {
    return { ...figure, error: error.message };
  }
}

/** The rows of the elementary effects of an output of Morris, the largest mu* first. */
export function morrisRows(output, parameters) {
  return parameters
    .map((id, k) => ({ id, mu: output.mu[k], muStar: output.muStar[k], sigma: output.sigma[k], muStarConf: output.muStarConf?.[k] ?? null }))
    .sort((a, b) => (Number.isFinite(b.muStar) ? b.muStar : -Infinity) - (Number.isFinite(a.muStar) ? a.muStar : -Infinity));
}
