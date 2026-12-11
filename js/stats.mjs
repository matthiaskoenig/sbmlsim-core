// The statistics of the analyses in a JavaScript host (since 0.43.0): every function of
// `sbmlsim_core.stats` of python, the Rust of the crate `sbmlsim-stats` in `compiler.wasm`.
//
// Plain ECMAScript without dependencies and without APIs of Node, so it runs in browsers as well:
//
//   import { createCompiler } from "sbmlsim-core/compile";
//   import { createStats } from "sbmlsim-core/stats";
//   const stats = createStats({ compiler: await createCompiler({ compiler: compilerWasm }) });
//   const fisher = stats.fisherStatistics(stats.gram(jacobian), 0.05, 20);
//   const [low, high] = stats.fisherIntervals([1.0, 0.3], fisher.standardErrors, ["LINEAR", "LOG10"], { dof: 18 });
//   const u = stats.unitPoints(2, 1024, { design: "sobol", seed: 1 });
//   const [q, qLow, qHigh, n] = stats.quantileCi(u.map((row) => row[0] + row[1]), 0.95);
//
// The functions are those of python with their names in camelCase (`quantile_ci` is
// `quantileCi`), their values and their errors: the module only converts the arguments and the
// results, the function and the checks of its arguments are the Rust python calls
// (`stats_call` of `crates/wasm/src/stats.rs`), so a page gives the bits of python.
//
// - The required arguments of python are the arguments of the function, in its order; every
//   optional or keyword-only argument of python is a key of an object of options after them, in
//   camelCase (`fold`, `level`, `rankTolerance`, `seed`, ...). An option `undefined` or `null`
//   takes the default of python.
// - An array is any array of numbers (a typed array of numbers included, not of BigInts), nested arrays are the dimensions
//   of numpy (a matrix is an array of its rows) and a number alone is an array of no dimension;
//   it is read in the order numpy ravels it. A matrix of no rows has no nested form: `[]` is a
//   vector of no values.
// - A vector of a result is a `Float64Array`, a matrix an array of `Float64Array` rows, a tuple
//   of python an array, a dictionary an object with its keys in camelCase, `None` `null`.
// - An argument python refuses throws a `StatsError` with the message of python and `kind`, the
//   class of the exception of python (`ValueError`, `OverflowError`, `ZeroDivisionError` or
//   `IndexError`); an argument of a type python refuses throws a `TypeError`.
//
// The doubles cross the boundary as their bits, so the infinities, `-0` and `NaN` arrive as they
// are given, and the results of a page are the ones of python and of the crate natively, bit for
// bit (a `NaN` is a `NaN`: JavaScript keeps no payload of it). Where python writes a number into
// a message as it was given (`'1'` of the int 1), JavaScript cannot tell 1 from 1.0 and the
// message has the double (`'1.0'`); and `null` takes the default where python refuses `None`.

import { createCalls } from "./calls.mjs";

/** An argument the statistics refuse, with the message of python and the kind of its error. */
export class StatsError extends Error {
  /**
   * @param {string} kind the class of the exception of python: `ValueError`, `OverflowError`,
   *   `ZeroDivisionError` or `IndexError`
   * @param {string} message the message of python
   */
  constructor(kind, message) {
    super(message);
    this.name = "StatsError";
    /** The class of the exception python raises for the argument. */
    this.kind = kind;
  }
}

/** The kinds of the arguments of the statistics besides the ones of `calls.mjs`. */
const STATS_KINDS = {
  /** booleans of any shape, `np.asarray(values, dtype=bool)`: a number is true unless 0 */
  booleans: (request, value, what) => request.doubles(value, what),
  /** a name (a scale, a design, a side): python refuses another value with its message */
  name: (request, value) => value,
  /** the names of the scales of the parameters */
  names: (request, value, what) => Array.from(iterable(request, value, what)),
  /** texts, the targets of a covariance, each as `String` writes it (`str` of python) */
  strings: (request, value, what) => Array.from(iterable(request, value, what), String),
  /** the pids of a precision, which its error names */
  pids: (request, value, what) => Array.from(iterable(request, value, what)),
  /** a marginal of a covariance, `[family, mean, sd]` */
  marginal: (request, value, what) => {
    const items = Array.from(iterable(request, value, what));
    if (items.length !== 3 || typeof items[0] !== "string") {
      throw new TypeError(`${request.name}(): ${what} is [family, mean, sd]`);
    }
    return [items[0], request.number(items[1], `the mean of ${what}`), request.number(items[2], `the sd of ${what}`)];
  },
  /** the units of the targets of a covariance, of which the validation counts the items */
  count: (request, value, what) => String(Array.from(iterable(request, value, what)).length),
};

/** The value if it is iterable and no string (python refuses a `str` for a list), else a `TypeError`. */
function iterable(request, value, what) {
  if (
    value === null ||
    value === undefined ||
    typeof value === "string" ||
    typeof value[Symbol.iterator] !== "function"
  ) {
    throw new TypeError(`${request.name}(): ${what} is an array, not ${typeof value === "string" ? "a string" : String(value)}`);
  }
  return value;
}

/**
 * The functions of `sbmlsim_core.stats`: the name of python, the required arguments of python
 * (`name:kind`) and the options, every optional or keyword-only argument of python by its name
 * in camelCase (a kind ending in `!` is required, the keyword-only `seed` and `lognormal`).
 */
const FUNCTIONS = {
  sse: [["residuals:array"]],
  mse: [["residuals:array"]],
  rmse_from_mse: [["mse:number"]],
  aic_from_mse: [["mse:number", "n:integer", "k:integer"]],
  bic_from_mse: [["mse:number", "n:integer", "k:integer"]],
  r_squared: [["y_observed:array", "y_predicted:array"]],
  fold_counts: [["y_observed:array", "y_predicted:array"], { fold: "number" }],
  fold_accepted: [["y_observed:array", "y_predicted:array"], { fold: "number" }],
  sd_accepted: [["y_observed:array", "y_predicted:array", "y_sd:array"], { k: "number" }],
  gmfe: [["y_observed:array", "y_predicted:array"]],
  afe: [["y_observed:array", "y_predicted:array"]],
  nrmse: [["nres:array"]],
  guest_limits: [["observed:array"]],
  within_guest: [["observed:array", "predicted:array"]],
  subset_agreement: [["y_observed:array", "y_predicted:array"]],
  gram: [["jacobian:array"]],
  fisher_statistics: [
    ["information:array", "cost:number", "n:integer"],
    { likelihood: "boolean", rankTolerance: "number" },
  ],
  fisher_decomposition: [["information:array"]],
  fisher_statistics_of_decomposition: [
    ["spectrum:array", "inverse:array", "cost:number", "n:integer"],
    { likelihood: "boolean", rankTolerance: "number" },
  ],
  fisher_intervals: [
    ["values:array", "standard_errors:array", "scales:names"],
    { level: "number", dof: "number" },
  ],
  fisher_relative_errors: [["values:array", "standard_errors:array", "scales:names"]],
  posterior_laplace: [["precision:array"], { pids: "pids", opid: "text", rankTolerance: "number" }],
  rank_correlation: [["r:array"]],
  normal_correlation: [["r:array"]],
  log_sd: [["scale:name", "sd:number"]],
  lognormal_cv: [["sigma:number"]],
  mean_se: [["x:array"]],
  sd_se: [["x:array"]],
  quantile: [["x:array", "q:number"]],
  quantiles: [["x:array", "qs:array"]],
  quantile_ci: [["x:array", "q:number"], { level: "number" }],
  prediction_band: [["values:array", "kind:text", "probabilities:array"], { a: "number", b: "number", s: "number" }],
  first_order_given_data: [["x:array", "y:array"], { nBins: "integer" }],
  precise: [["values:array", "rel_tol:number"]],
  interval_parameters: [["low:number", "high:number"], { level: "number", lognormal: "boolean!" }],
  unit_points: [["d:integer", "n:integer"], { design: "name", seed: "seed!", start: "integer" }],
  copula: [["u:array", "r:array"]],
  normal_score_rho: [["m:number", "a:marginal", "b:marginal"], { scale: "text" }],
  nearest_correlation: [["matrix:array"], { maxIterations: "integer", tol: "number" }],
  is_psd: [["matrix:array"], { rtol: "number" }],
  validate_covariance: [["targets:strings", "matrix:array"], { kind: "text", units: "count" }],
  p_values: [["satisfied:booleans", "p0:number", "side:name"], { margin: "number" }],
  confidence_sequence: [["satisfied:booleans"], { level: "number" }],
  decide: [["p_values:array", "alpha:number"]],
  decision: [["p_greater:array", "p_less:array", "p_equivalent:array", "alpha:number"]],
  needed: [["estimate:number", "n:integer", "p0:number", "margin:number", "alpha:number"]],
  family_level: [["level:number", "m:integer"]],
  group_means: [
    ["values:array", "size:integer", "groups:integer"],
    { geometric: "boolean", seed: "seed!" },
  ],
  bands: [["distribution:array", "qs:array"]],
  norm_cdf: [["x:array"]],
  norm_ppf: [["q:array"]],
  t_cdf: [["x:array", "df:array"]],
  t_ppf: [["q:array", "df:array"]],
  chi2_cdf: [["x:array", "df:array"]],
  chi2_ppf: [["q:array", "df:array"]],
  erf: [["x:array"]],
  gamma: [["x:array"]],
};

/**
 * The statistics of a compiler: every function of `sbmlsim_core.stats` of python by its name in
 * camelCase and its constants by their names (`EPS`, `MARGIN`, `MIXTURE`, ...).
 *
 * @param {{compiler: {exports: WebAssembly.Exports}}} options the compiler of `createCompiler`
 *   (`compile.mjs`) of a `compiler.wasm` built with the feature `stats`, the default
 * @returns {object} the functions and the constants, synchronous
 */
export function createStats({ compiler } = {}) {
  if (!compiler) throw new TypeError("createStats needs the compiler of createCompiler");
  const stats = createCalls({
    compiler,
    call: "stats_call",
    feature: "stats",
    ErrorClass: StatsError,
    functions: FUNCTIONS,
    kinds: STATS_KINDS,
    bigints: false,
  });
  // `MIXTURE` is a tuple of python, which cannot change
  stats.MIXTURE = Object.freeze(stats.MIXTURE);
  return Object.freeze(stats);
}
