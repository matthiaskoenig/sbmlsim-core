// The settings of the dashboard and the options of the engine they give: `openPetab` takes the
// tolerances of the integrator, `problem.fit` the optimizer. Every field is the text of its
// input; an empty field is the default of the engine, which the page shows beside it.

/** The optimizers of the engine. */
export const ALGORITHMS = [
  { value: "trustRegion", label: "Trust region reflective" },
  { value: "levenbergMarquardt", label: "Levenberg-Marquardt" },
  { value: "differentialEvolution", label: "Differential evolution" },
];

/** The fields of the settings which apply when a problem is opened, not when it is fitted. */
export const OPEN_FIELDS = ["relativeTolerance", "absoluteTolerance", "workers"];

/**
 * The settings of a new dashboard: ten starts of the trust region, the engine's defaults
 * everywhere else, and a worker per core but one, at most eight.
 *
 * @param {{cores?: number}} [host] the cores of the machine (`navigator.hardwareConcurrency`)
 */
export function defaultSettings({ cores = 4 } = {}) {
  return {
    starts: 10,
    seed: 0,
    algorithm: "trustRegion",
    maxIterations: "",
    gradientTolerance: "",
    stepTolerance: "",
    costTolerance: "",
    maxSeconds: "",
    population: "",
    mutation: "",
    ditherLow: "",
    ditherHigh: "",
    crossover: "",
    evolutionTolerance: "",
    evolutionAbsoluteTolerance: "",
    polish: true,
    evolutionSeed: "",
    relativeTolerance: "",
    absoluteTolerance: "",
    workers: Math.max(1, Math.min(8, cores - 1)),
  };
}

/** The tolerances of the least squares: of the trust region, the Levenberg-Marquardt and the
 * polish of an evolution. */
const LEAST_SQUARES = ["costTolerance", "stepTolerance", "gradientTolerance"];

/** The settings of a differential evolution, `sbmlsim_fit::Evolution`. */
const EVOLUTION = [
  "population",
  "evolutionSeed",
  "mutation",
  "ditherLow",
  "ditherHigh",
  "crossover",
  "evolutionTolerance",
  "evolutionAbsoluteTolerance",
  "polish",
];

/** The values of the advanced settings which are the defaults of the engine, but empty. */
const UNSET = { evolutionSeed: 0, polish: true };

/**
 * The advanced settings of an optimizer, which the form shows on demand: every setting of the
 * optimizer beyond the starts, the iterations and the time.
 *
 * @param {string} algorithm a value of `ALGORITHMS`
 * @returns {string[]} the fields
 */
export function advancedFields(algorithm) {
  return algorithm === "differentialEvolution" ? [...EVOLUTION, ...LEAST_SQUARES] : [...LEAST_SQUARES];
}

/** The number of advanced settings of the chosen optimizer which are not its defaults. */
export function changedAdvanced(settings) {
  const fixed = !empty(settings.mutation);
  return advancedFields(settings.algorithm).filter((field) => {
    if (fixed && (field === "ditherLow" || field === "ditherHigh")) return false;
    const value = settings[field];
    if (field in UNSET && (value === UNSET[field] || String(value ?? "").trim() === String(UNSET[field]))) return false;
    return field === "polish" || !empty(value);
  }).length;
}

/** Whether a field is empty, the default of the engine. */
function empty(value) {
  return value === undefined || value === null || String(value).trim() === "";
}

/** Reads the fields of the settings into the options, noting the refused ones in `errors`. */
function reader(settings, errors) {
  const read = (field, check, message) => {
    const value = settings[field];
    if (empty(value)) return undefined;
    const number = Number(String(value).trim());
    if (!Number.isFinite(number) || !check(number)) {
      errors[field] = message;
      return undefined;
    }
    return number;
  };
  return {
    whole: (field, least) =>
      read(field, (n) => Number.isInteger(n) && n >= least, `a whole number of at least ${least}`),
    positive: (field) => read(field, (n) => n > 0, "a positive number"),
    within: (field, low, high, open) =>
      read(field, (n) => n >= low && (open ? n < high : n <= high), `a number between ${low} and ${high}`),
    atLeast: (field, least) => read(field, (n) => n >= least, `a number of at least ${least}`),
  };
}

/** Sets `key` of `target` to a value which is not `undefined`. */
function put(target, key, value) {
  if (value !== undefined) target[key] = value;
}

/**
 * The options of `problem.fit` of the settings.
 *
 * @param {object} settings the settings of the page
 * @returns {{options: object, errors: Record<string, string>}} the options, and what is wrong
 *   with a field by its name (then the options are not to be used)
 */
export function fitRequest(settings) {
  const errors = {};
  const read = reader(settings, errors);
  const options = {};
  put(options, "starts", read.whole("starts", 1));
  put(options, "seed", read.whole("seed", 0));
  if (settings.algorithm === "differentialEvolution") {
    const evolution = { seed: read.whole("evolutionSeed", 0) ?? 0 };
    put(evolution, "population", read.whole("population", 4));
    put(evolution, "f", read.within("mutation", 0, 2, true));
    // the engine draws no factor of a fixed mutation from the dither, which is then not read
    if (empty(settings.mutation)) {
      const low = read.within("ditherLow", 0, 2, true);
      const high = read.within("ditherHigh", 0, 2, true);
      if (!errors.ditherLow && !errors.ditherHigh && (low !== undefined || high !== undefined)) {
        // the other end of the range is the one of the engine, `[0.5, 1]`
        const dither = [low ?? 0.5, high ?? 1];
        if (dither[0] <= dither[1]) evolution.dither = dither;
        else if (high === undefined) errors.ditherLow = "a number from 0 to the upper end of the dither, 1 by default";
        else errors.ditherHigh = "a number from the lower end of the dither to 2";
      }
    }
    put(evolution, "cr", read.within("crossover", 0, 1));
    put(evolution, "tol", read.atLeast("evolutionTolerance", 0));
    put(evolution, "atol", read.atLeast("evolutionAbsoluteTolerance", 0));
    evolution.polish = settings.polish !== false;
    options.algorithm = { differentialEvolution: evolution };
  } else {
    options.algorithm = settings.algorithm ?? "trustRegion";
  }
  put(options, "maxIterations", read.whole("maxIterations", 1));
  put(options, "gradientTolerance", read.positive("gradientTolerance"));
  put(options, "stepTolerance", read.positive("stepTolerance"));
  put(options, "costTolerance", read.positive("costTolerance"));
  put(options, "maxSeconds", read.positive("maxSeconds"));
  read.whole("workers", 1);
  return { options, errors };
}

/**
 * The options of `openPetab` of the settings: the tolerances of the integrator.
 *
 * @param {object} settings the settings of the page
 * @returns {{options: object, errors: Record<string, string>}}
 */
export function openRequest(settings) {
  const errors = {};
  const read = reader(settings, errors);
  const options = {};
  put(options, "relativeTolerance", read.positive("relativeTolerance"));
  put(options, "absoluteTolerance", read.positive("absoluteTolerance"));
  return { options, errors };
}

/** The number of workers of the settings, `undefined` for a field which is none. */
export function workersOf(settings) {
  const workers = Number(settings.workers);
  return Number.isInteger(workers) && workers >= 1 ? workers : undefined;
}
