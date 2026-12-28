// The fit of a document `fitproblem/1` and the analyses of a fit in a page (since 0.48.0), the
// arithmetic in `compiler.wasm` and the simulations and the observables of the host (sbmlsim's
// `Custom`) in the page, the functions of `sbmlsim_core.fitproblem` of python by the same names:
//
//   import { createCompiler } from "./compile.mjs";
//   import { analyses, fisher, fit } from "./fit.mjs";
//   const compiler = await createCompiler({ compiler: bytes });
//   const done = await fit(document, { model: sbml }, { compiler, simulate, seed: 1234,
//     identifiability: { fisher: {}, metrics: true } });
//
// `drawSeed` of the options of every function is the seed of the draws of distrib of the models
// (`draw_seed` of python), apart from `seed`, the seed of the starts of a fit: every condition
// draws from the child seed of its index, the same at every evaluation; a document of models
// with draws refuses a fit and the analyses without it, naming `drawSeed`.
//   const information = await fisher(document, { model: sbml }, { k: 0.2 }, { compiler, simulate });
//
// `simulate(simulations, models)` simulates the requests of `simulation/1` (`[{model, request}]`)
// with the compiled models of the request `models` of the document (`"cost"` or `"evaluation"`,
// `compileFitModel(document, models, {request})` of `fitproblem.mjs`) and resolves to the table
// `{columns, nRows, values}` (or `{error, kind}`) of every one; `observe(question, models)`
// answers the observables of the host of the simulations told last. The answers are the ones of
// python: the shapes of `to_dict()` and of the tables of sbmlsim 0.57, a `NaN` of a table `null`
// and an infinity the string `"inf"`/`"-inf"`, as the records of sbmlsim write them. The
// jacobian of a Fisher information and the gradient of the sampler `nuts` are the forward
// sensitivities of the engine: `simulate` is asked for requests with `sensitivities`, whose
// tables carry them (`sensitivities` of a table of `simulate` of the loader and of a pool).
//
// Plain ECMAScript without dependencies and without APIs of Node.

import { askTell, callJson, documentInput, drawSeed, parseJson, seedDigits, withSeed } from "./calls.mjs";
import { FIT_FAILED_RUN, FitProblemError, build, fitRequest } from "./fitproblem.mjs";

/** The error of a call which failed. */
function fail(json) {
  return new FitProblemError(json.kind, json.message, json.gaps ?? []);
}

/** The error of a host without the function `observe` of observables it is asked for. */
function noObserve() {
  return new FitProblemError(
    "analysis",
    "the analyses read observables of the host (Custom) and were given no observe function to compute them",
  );
}

/** Opens the analyses of a document, the handle; `fitted` the values of a fit, `draws` the seed of the draws. */
function open(compiler, document, models, request, fitted, draws) {
  const text = withSeed(documentInput(document, models, { analysis: request, fitted }), seedDigits(draws, "drawSeed"));
  return parseJson(callJson(compiler, "fitproblem_analysis_open", text, fail).text).analysis;
}

/** Runs the analyses of a handle ask/tell, and closes it. */
async function run(compiler, handle, { simulate, observe, stop, asked }) {
  try {
    return await askTell(compiler, "fitproblem_analysis", handle, { simulate, observe, stop, asked, fail, noObserve });
  } finally {
    compiler.exports.fitproblem_analysis_close(handle);
  }
}

/**
 * The analyses of a document at a parameter set, `analyses` of python.
 *
 * @param {object|string} document the document `fitproblem/1` or its JSON text
 * @param {Record<string, string|{sbml: string, description?: object}>} models the models by id
 * @param {object} request `{parameter_set: {sid, values}, fisher, posterior, metrics, profile,
 *   predictive_check, sample}`, each absent where it is not asked for, see the page Fit problems
 * @param {{compiler: {exports: object}, simulate: Function, observe?: Function, drawSeed?:
 *   bigint|number}} host the compiler of `compile.mjs`, the host of the simulations and the seed
 *   of the draws of distrib of the models
 * @returns {Promise<object>} the answer of every analysis asked for
 * @throws {FitProblemError} for what the analyses refuse
 */
export async function analyses(document, models, request, { compiler, simulate, observe, drawSeed: draws } = {}) {
  if (typeof simulate !== "function") throw new TypeError("the analyses are given the function simulate");
  const handle = open(compiler, document, models, request, undefined, draws);
  return run(compiler, handle, { simulate, observe });
}

/** A parameter set of a request: its id and the values by the ids of the parameters. */
function parameterSet(values, sid) {
  return { sid: sid ?? "parameter_set", values };
}

/** The one analysis `name` of a parameter set. */
async function one(name, document, models, values, options, request) {
  const { compiler, simulate, observe, sid, drawSeed: draws, ...rest } = options;
  const answer = await analyses(
    document,
    models,
    { parameter_set: parameterSet(values, sid), ...request(rest) },
    { compiler, simulate, observe, drawSeed: draws },
  );
  return answer[name];
}

/**
 * The Fisher information of a parameter set (pid to value), `fisher` of python;
 * `options.alpha`, `step`, `rank_tolerance` and `jacobian` (`"auto"` or `"central_differences"`).
 *
 * @returns {Promise<object>} `FisherInformation.to_dict()`
 */
export function fisher(document, models, values, options = {}) {
  return one("fisher", document, models, values, options, (rest) => ({ fisher: rest }));
}

/**
 * The Laplace approximation of the posterior at a parameter set, `posterior` of python;
 * `options.step`, `rank_tolerance` and `fisher`, a Fisher information of the set to reuse.
 *
 * @returns {Promise<object>} `ParameterPosterior.to_dict()`
 */
export function posterior(document, models, values, options = {}) {
  return one("posterior", document, models, values, options, (rest) => ({ posterior: rest }));
}

/**
 * The tables `datapoints`, `mappings` and `summary` of the metrics at a parameter set, `metrics`
 * of python.
 *
 * @returns {Promise<{datapoints: object, mappings: object, summary: object}>} each `{columns, rows}`
 */
export function metrics(document, models, values, options = {}) {
  return one("metrics", document, models, values, options, () => ({ metrics: true }));
}

/**
 * The profile likelihood of parameters around a parameter set, `profile` of python;
 * `options.pids` (every parameter without) and the fields of `ProfileSettings`.
 *
 * @returns {Promise<object>} `IdentifiabilityResult.to_dict()` without its duration
 */
export function profile(document, models, values, options = {}) {
  return one("profile", document, models, values, options, ({ pids = [], ...settings }) => ({
    profile: { settings, pids },
  }));
}

/**
 * The samples of the posterior at a parameter set (pid to value) by Markov chain Monte Carlo,
 * `sample` of python: the samplers run in `compiler.wasm` and every batch of their points is one
 * call of `simulate`, so a pool simulates the chains next to each other. `options.settings` are
 * the settings of `sample/1` (`method`, `samples`, `seed`, `max_seconds` and the block of the
 * method: `proposal`, `tempering`, `ensemble` or `nuts`) and `options.starts` the points the
 * chains start from, the values of the parameters in their units, the parameter set without. The
 * method `nuts`, the No-U-Turn sampler, reads the gradient of the forward sensitivities of the
 * engine, which `simulate` is asked for. `max_seconds` is watched on the clock of the page, and
 * `options.signal` stops the sampling alike: at its next batch, with the samples of the
 * iterations it completed (`stopped`). `options.onProgress({iterations, evaluations, seconds})`
 * is called after every batch which completed an iteration, and at the end.
 *
 * @returns {Promise<object>} the answer `posteriorsample/1`: the chains in the space the
 *   optimizer searches, their `diagnostics`, and `nuts` for the method `nuts`
 */
export async function sample(document, models, values, options = {}) {
  const { compiler, simulate, observe, sid, drawSeed: draws, starts = [], settings = {}, onProgress, signal, ...rest } =
    options;
  const unknown = Object.keys(rest);
  if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
  if (typeof simulate !== "function") throw new TypeError("the analyses are given the function simulate");
  const limit = settings.max_seconds;
  if (limit !== undefined && limit !== null && !(limit >= 0)) throw new TypeError("max_seconds is a number of seconds");
  signal?.throwIfAborted();
  const request = { parameter_set: parameterSet(values, sid), sample: { starts, settings } };
  const handle = open(compiler, document, models, request, undefined, draws);
  const began = performance.now();
  const seconds = () => (performance.now() - began) / 1000;
  let reported = -1;
  const report = ({ iterations, evaluations }) => {
    if (iterations === reported) return;
    reported = iterations;
    onProgress?.({ iterations, evaluations, seconds: seconds() });
  };
  const answer = await run(compiler, handle, {
    simulate,
    observe,
    stop: () => signal?.aborted || (typeof limit === "number" && seconds() >= limit),
    asked: ({ progress }) => {
      if (progress !== undefined) report(progress);
    },
  });
  report(answer.sample);
  return { ...answer.sample, seconds: seconds() };
}

/**
 * The predictive check of a document at parameter vectors (the values of the parameters in their
 * units, one row per vector), `predictive_check` of python: `variability` is `{factors: {target:
 * distribution}, covariance, between}`, `options.n_subjects` (required) the subjects of every
 * vector (and study), `seed` the seed of the subjects and the groups, drawn without one as sbmlsim
 * draws one (the answer keeps it), and `indices`, `quantiles`, `groups`, `design` and `studies`.
 *
 * @returns {Promise<object>} the bands of the data points and the coverage
 */
export async function predictiveCheck(document, models, parameters, variability, options = {}) {
  const { compiler, simulate, observe, seed = drawSeed(), drawSeed: draws, ...rest } = options;
  if (!Number.isInteger(rest.n_subjects)) throw new TypeError("a predictive check is given n_subjects");
  // the parameter set of the analyses is the first vector, of every parameter of the problem
  // (the estimated noise parameters of the document included)
  const answer = await analyses(
    document,
    models,
    { predictive_check: { parameters, variability, options: { ...rest, seed } } },
    { compiler, simulate, observe, drawSeed: draws },
  );
  return answer.predictive_check;
}

/**
 * Fits a document in the page, `fit` of python: the request of the cost of `build(document,
 * models, {fit: {seed, ...options}})` from the starts of the seed (`fitRequest` of
 * `fitproblem.mjs`), and the analyses of `identifiability` (a request of `analyses` without a
 * parameter set) at the best run, the parameter set `fit`, into `identifiability`; what they
 * refuse is refused before the first start runs. A fit whose every run failed has no optimum to
 * analyse: its answer keeps its runs, with `identifiability` `null` and the refusal of the
 * analyses as `identifiability_error`.
 *
 * @param {object|string} document the document `fitproblem/1` or its JSON text
 * @param {Record<string, string|{sbml: string, description?: object}>} models the models by id
 * @param {{compiler: {exports: object}, simulate: Function, observe?: Function, signal?:
 *   AbortSignal, seed: number, drawSeed?: bigint|number, identifiability?: object}} options the
 *   host, the seed of the starts, the seed of the draws of distrib of the models, the analyses
 *   and the options of the fit of `build` (`algorithm`, `size`, `sampling`, `min_bound`,
 *   `max_seconds`, `arguments`)
 * @returns {Promise<object>} the fit of `fitRequest`, with `identifiability`
 * @throws {FitProblemError} for a document of models with draws without `drawSeed`
 */
export async function fit(document, models, options = {}) {
  const { compiler, simulate, observe, signal, identifiability, drawSeed: draws, ...fitOptions } = options;
  if (typeof simulate !== "function") throw new TypeError("a fit is given the function simulate");
  // refused by the name of its option, before the build names it the seed of a fit problem
  seedDigits(draws, "drawSeed");
  const built = build(document, models, { compiler, fit: fitOptions, seed: draws });
  const drawing = Object.entries(built.draws ?? {});
  if (drawing.length > 0 && (draws === undefined || draws === null)) {
    // refused before a start runs, as the document problem of python refuses it
    const named = drawing.map(([model, ids]) => `model '${model}' draws ${ids.join(", ")}`).join(" and the ");
    throw new FitProblemError(
      "model",
      `The ${named} of distrib in its initial assignments: give drawSeed, the seed of the draws.`,
    );
  }
  if (identifiability !== undefined) {
    // the analyses are opened once before the fit, so what they refuse is refused before a start
    compiler.exports.fitproblem_analysis_close(open(compiler, document, models, identifiability, undefined, draws));
  }
  const done = await fitRequest(built.cost.request, {
    compiler,
    simulate: (simulations) => simulate(simulations, "cost"),
    observe: observe ? (question) => observe(question, "cost") : undefined,
    models: Object.keys(built.cost.models),
    signal,
  });
  if (identifiability === undefined) return done;
  if (done.status === FIT_FAILED_RUN) {
    // a fit whose every run failed has no optimum to analyse, as natively: its runs are the
    // answer, with the refusal of the analyses in place of them
    const first = done.runs[0];
    return {
      ...done,
      identifiability: null,
      identifiability_error: `The analyses of the optimum of the fit: every run of the fit failed, ${first?.message ?? FIT_FAILED_RUN}`,
    };
  }
  const handle = open(compiler, document, models, identifiability, done.x, draws);
  return { ...done, identifiability: await run(compiler, handle, { simulate, observe }) };
}
