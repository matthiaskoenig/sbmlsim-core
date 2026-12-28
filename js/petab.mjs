// PEtab v2 in a JavaScript host (since 0.39.0): a problem read, simulated, evaluated and (since
// 0.40.0) fitted in a page.
//
// Plain ECMAScript without dependencies and without APIs of Node, so it runs in browsers as well:
//
//   import { createCompiler } from "sbmlsim-core/compile";
//   import { createRuntime } from "sbmlsim-core";
//   import { openPetab } from "sbmlsim-core/petab";
//   const compiler = await createCompiler({ compiler: compilerWasm });
//   const runtime = await createRuntime({ engine, mathlib }); // or a pool of `pool.mjs`
//   const problem = await openPetab({ compiler, runtime, files }); // {name: text or bytes}
//   const { llh, chi2, logPrior, simulationTable } = await problem.evaluate(); // the nominal values
//   const simulations = await problem.simulations(x); // the results of the requests at x
//   const { x: optimum, objective } = await problem.fit({ starts: 4 }); // the fit (since 0.40.0)
//   problem.close();
//
// What a problem is, its plan and its likelihood are the Rust of `sbmlsim-petab` in
// `compiler.wasm` (the calls `petab_open`, `petab_model`, `petab_requests`, `petab_evaluate`
// and `petab_close` of `crates/wasm/src/petab.rs`), the problem of the command line
// (`sbmlsim-core petab`) and of python (`sbmlsim_core.petab`); this module only simulates the
// requests of the plan with the engine of the page, the loader of `loader.mjs` on the thread
// of the caller or the workers of `pool.mjs`. Since that engine is `engine.wasm`, which the
// command line runs as well, an evaluation in a page gives the bits of the command line.
//
// A fit (since 0.40.0) is the optimizer of `sbmlsim-fit` in `compiler.wasm` (`petab_fit_open`,
// `petab_fit_ask`, `petab_fit_tell`, `petab_fit_stop` and `petab_fit_close`), driven ask/tell:
// it asks for the simulations of its next evaluations (the `k + 1` evaluations of the finite
// differences of a jacobian, the members of a generation), this module simulates them on the
// engine of the page, on the workers of a pool next to each other, and tells their results.
// The optimizer and its evaluations are the ones of `sbmlsim-core petab --fit`.
//
// The analyses at a point are the ones of `sbmlsim-petab` in `compiler.wasm` as well, their
// simulations on the engine of the page: `profile` and `fisher` ask/tell (`petab_analysis_*`),
// `sensitivity` evaluates the points of the design of `petab_sensitivity_design` and reads the
// indices off them (`petab_sensitivity_indices`), `predict` simulates the requests of a fine
// grid of times (`petab_predict_requests`, `petab_predict`). Their answers are the inputs of
// `profiles`, `correlation`, `sensitivity` and `observables` of `createFitPlots` as they are.
//
// The selection of a model among candidates which estimate different parameters (`select`) is
// the search of `sbmlsim-petab` in `compiler.wasm` (`petab_select_*`), ask/tell: it asks for the
// simulations of the fits of every start of every candidate of a step at once, which the
// workers of a pool run next to each other.

import { bytesOf, camel, encodeResults, parseJson, seedDigits, stringifyJson, withSeed } from "./calls.mjs";
import { withBuffers } from "./compile.mjs";
import { FIT_CONVERGED, FIT_METHODS } from "./fitproblem.mjs";
import { EngineError } from "./loader.mjs";
import { simulationSlots } from "./pool.mjs";

/** The exports of `compiler.wasm` a problem needs. */
const PETAB_EXPORTS = [
  "allocate",
  "deallocate",
  "memory",
  "petab_open",
  "petab_model",
  "petab_requests",
  "petab_draw_starts",
  "petab_evaluate",
  "petab_close",
];

/** The exports of `compiler.wasm` a fit needs, the feature `fit` of `sbmlsim-wasm`. */
const FIT_EXPORTS = [
  "petab_fit_open",
  "petab_fit_ask",
  "petab_fit_tell",
  "petab_fit_stop",
  "petab_fit_close",
];

/**
 * The exports of `compiler.wasm` the analyses of a problem need (the profile likelihood, the
 * Fisher information, the global sensitivity and the prediction), the feature `fit`.
 */
const ANALYSIS_EXPORTS = [
  "petab_analysis_open",
  "petab_analysis_ask",
  "petab_analysis_tell",
  "petab_analysis_close",
  "petab_sensitivity_design",
  "petab_sensitivity_indices",
  "petab_predict_requests",
  "petab_predict",
];

/**
 * The exports of `compiler.wasm` the sampling of the posterior of a problem needs, the feature
 * `petab`.
 */
const SAMPLE_EXPORTS = [
  "petab_sample_open",
  "petab_sample_ask",
  "petab_sample_tell",
  "petab_sample_stop",
  "petab_sample_close",
];

/** How the starts of a fit are drawn, the `sampling` of `fit` and of `drawStarts`. */
export const START_SAMPLINGS = Object.freeze(["uniform", "prior"]);

/**
 * The exports of `compiler.wasm` the prediction bands of an ensemble need, the feature `petab`.
 */
const ENSEMBLE_EXPORTS = ["petab_ensemble_open", "petab_ensemble_ask", "petab_ensemble_tell", "petab_ensemble_close"];

/**
 * The exports of `compiler.wasm` the selection of a model of a problem needs, the feature `fit`.
 */
const SELECT_EXPORTS = ["petab_select_open", "petab_select_ask", "petab_select_tell", "petab_select_close"];

/** The methods of the search of `select`, in camel case. */
export const SELECT_METHODS = ["forward", "backward", "lateral", "bruteForce", "famos"];

/** The methods of the method scheme of FAMoS (`famos.methodScheme` of `select`). */
export const FAMOS_METHODS = ["forward", "backward", "lateral", "mostDistant"];

/** The information criteria of `select`. */
export const SELECT_CRITERIA = ["AIC", "AICc", "BIC"];

/** The samplers of `sample`, in camel case. */
export const SAMPLE_METHODS = ["adaptiveMetropolis", "parallelTempering", "adaptiveParallelTempering", "ensemble", "nuts"];

/** The most simulations a global sensitivity hands the engine at once. */
const SENSITIVITY_BATCH = 1024;

/** The most simulations of the problems on a pool which are in its queue at once. */
const POOL_WINDOW = 256;

/** A problem which `compiler.wasm` refuses to read, plan or compile, with its message. */
export class PetabError extends Error {
  constructor(message) {
    super(message);
    this.name = "PetabError";
  }
}

/** A number of an answer of the module: a number, or `"NaN"`, `"Infinity"`, `"-Infinity"`. */
function number(value) {
  return typeof value === "number" ? value : Number(value);
}

/** The numbers of an answer as a `Float64Array`. */
function numbers(values) {
  return Float64Array.from(values, number);
}

/** The text of a file: a string as it is, bytes as UTF-8. */
function fileText(name, content) {
  if (typeof content === "string") return content;
  if (content instanceof ArrayBuffer || ArrayBuffer.isView(content)) {
    return new TextDecoder("utf-8", { fatal: true }).decode(content);
  }
  throw new TypeError(`the file ${name} is neither text nor bytes`);
}

/** The name of the YAML file of a problem: the one given, or the one file of `.yaml`/`.yml`. */
function yamlName(names, yaml) {
  if (yaml !== undefined) {
    if (!names.includes(yaml)) throw new PetabError(`the files have no ${yaml}`);
    return yaml;
  }
  const candidates = names.filter((name) => /\.ya?ml$/i.test(name));
  if (candidates.length !== 1) {
    throw new PetabError(
      `name the YAML file of the problem (yaml), the files have ${candidates.length} of them`,
    );
  }
  return candidates[0];
}

/** The JSON of the options of `petab_open` from those of `openPetab`. */
function openOptions({ parameterJacobian, relativeTolerance, absoluteTolerance, dataAtChange, extension, seed, ...rest }) {
  const unknown = Object.keys(rest);
  if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
  const options = {};
  if (parameterJacobian !== undefined) options.parameter_jacobian = parameterJacobian;
  if (relativeTolerance !== undefined) options.relative_tolerance = relativeTolerance;
  if (absoluteTolerance !== undefined) options.absolute_tolerance = absoluteTolerance;
  if (dataAtChange !== undefined) options.data_at_change = dataAtChange;
  if (extension !== undefined) options.extension = extension;
  return withSeed(JSON.stringify(options), seedDigits(seed, "the seed of a PEtab problem"));
}

/** The calls of the PEtab interface of one instance of `compiler.wasm`. */
class Interface {
  constructor(compiler) {
    const exports = compiler?.exports;
    const missing = PETAB_EXPORTS.filter((name) => exports?.[name] === undefined);
    if (missing.length > 0) {
      throw new Error(
        `compiler.wasm does not export ${missing.join(", ")}: it is built without the feature petab`,
      );
    }
    this.exports = exports;
  }

  /**
   * Calls a function of the module which writes `words` words of buffers to `out`, with the
   * arguments `head` and the buffers of `inputs`; gives the status and the bytes of the buffers
   * it wrote. Every buffer of the call is freed, whatever the call throws.
   */
  call(name, head, inputs, words) {
    return withBuffers(this.exports, "compiler.wasm", (buffers) => {
      const pointers = inputs.map((bytes) => buffers.put(bytes));
      const out = buffers.allocate(4 * words);
      const status = this.exports[name](...head, ...pointers.flat(), out);
      return { status, answers: buffers.results(out, words / 2) };
    });
  }

  /** A call of a JSON answer: the parsed answer, or the message as a `PetabError`. */
  json(name, head, inputs) {
    const { status, answers } = this.call(name, head, inputs, 2);
    const text = new TextDecoder().decode(answers[0]);
    if (status !== 1) throw new PetabError(text || `${name} failed`);
    return parseJson(text);
  }
}

/** Whether an error of a simulation is a failure of the simulation, not of the host. */
function isFailure(error) {
  return error instanceof EngineError || error?.name === "EngineError";
}

let nextPoolKey = 0;

/** A problem of PEtab v2 opened in a page, see `openPetab`. */
class PetabProblem {
  constructor(api, summary, engine) {
    this.api = api;
    this.handle = summary.handle;
    /** The ids of the models of the problem. */
    this.models = summary.models;
    /** The ids of the estimated parameters, in the order of a point. */
    this.parameters = summary.parameters;
    /** Their nominal values, the point of an evaluation without one. */
    this.nominal = numbers(summary.nominal);
    /** Their lower and upper bounds. */
    this.lower = numbers(summary.lower);
    this.upper = numbers(summary.upper);
    /** The number of the simulations of an evaluation, one per experiment of a model. */
    this.nSimulations = summary.simulations;
    /** The number of the measurements. */
    this.nMeasurements = summary.measurements;
    /**
     * The identity of the problem a store of results names (since 0.81.0, see `results.mjs`):
     * the `digest` of its files (`sha256:` and the hex of their SHA-256, the same for the same
     * files in python and on the command line), the version of the `engine` and the ids of the
     * estimated `parameters`.
     */
    this.identity = Object.freeze({ ...summary.identity, parameters: Object.freeze([...summary.identity.parameters]) });
    /**
     * The YAML file and the tables as the files give them: `yaml`, the YAML as an object, and
     * `conditions`, `experiments`, `observables`, `measurements`, `parameters` and `mappings`,
     * each `{ columns, rows }`, every row an object of its cells (text) by its columns; a kind
     * the problem has no file of is a table without columns and rows.
     */
    this.tables = tablesOf(summary.tables);
    /** Bound SciML networks, in stable identifier order. */
    this.networks = summary.networks ?? [];
    /**
     * The settings the engine takes where the options give none: the `relativeTolerance` and
     * the `absoluteTolerance` of the integrator (`null` for one per state), the `fitTolerance`
     * of the gradient, the step and the cost of a fit and its `maxIterations` (`null` for a
     * `compiler.wasm` without the feature fit).
     */
    const defaults = summary.defaults;
    this.defaults = {
      relativeTolerance: number(defaults.relative_tolerance),
      absoluteTolerance: defaults.absolute_tolerance === null ? null : number(defaults.absolute_tolerance),
      fitTolerance: number(defaults.fit_tolerance),
      maxIterations: defaults.max_iterations ?? null,
    };
    this.engine = engine;
    this.closed = false;
  }

  /** Throws for a closed problem. */
  checkOpen() {
    if (this.closed) throw new Error("the problem is closed");
  }

  /** The JSON of a point: `null` for the nominal values. */
  point(x) {
    if (x === undefined || x === null) return null;
    const values = Array.from(x);
    if (values.length !== this.parameters.length) {
      throw new TypeError(
        `the problem estimates ${this.parameters.length} parameters and the point has ${values.length} values`,
      );
    }
    if (values.some((value) => typeof value !== "number" || !Number.isFinite(value))) {
      throw new TypeError("the values of a point are finite numbers");
    }
    return values;
  }

  /** Export all fitted and frozen SciML weights as one HDF5 Uint8Array. */
  networkArrays(x) {
    this.checkOpen();
    const input = new TextEncoder().encode(JSON.stringify(this.point(x)));
    const { status, answers } = this.api.call("petab_network_arrays", [this.handle], [input], 2);
    if (status !== 1) throw new PetabError(new TextDecoder().decode(answers[0]));
    return answers[0];
  }

  /**
   * The requests of `simulation/1` of the simulations at a point (the nominal values without
   * one), each `{ model, request }` with the index of its model.
   */
  requests(x) {
    this.checkOpen();
    const point = this.point(x);
    const text = point === null ? "" : JSON.stringify(point);
    return this.api.json("petab_requests", [this.handle], [new TextEncoder().encode(text)]);
  }

  /**
   * Simulates every simulation of the problem at a point (the nominal values without one):
   * `[{ model, request, result }]` in the order of the simulations, the result
   * `{ columns, nRows, values }` of the loader or `{ error }`, the message of an engine which
   * failed. `signal` aborts the simulations not yet done.
   */
  async simulations(x, { signal } = {}) {
    const planned = this.requests(x);
    const results = await this.engine.simulate(planned, signal);
    return planned.map(({ model, request }, k) => ({ model, request, result: results[k] }));
  }

  /**
   * Evaluates the problem at a point (the nominal values without one), from the simulations of
   * `simulations` at that point when given, else from its own: `llh`, `chi2`, `logPrior`,
   * `logPriors` (by parameter), `unnormLogPosterior`, `simulated`, `sigma` and
   * `logLikelihoods` (per measurement, `Float64Array`s), `failures`
   * (`[{ simulation, message }]`) and `simulationTable`, the text
   * of the simulation table of PEtab. A simulation which failed gives `NaN` for its
   * measurements, and so a log-likelihood of `NaN`.
   */
  async evaluate(x, { simulations, signal } = {}) {
    const point = this.point(x);
    const done = simulations ?? (await this.simulations(point ?? undefined, { signal }));
    return this.evaluateSimulations(point, done);
  }

  /** The evaluation from the simulations at a point, see `evaluate`; synchronous. */
  evaluateSimulations(x, simulations) {
    this.checkOpen();
    const point = this.point(x);
    if (!Array.isArray(simulations) || simulations.length !== this.nSimulations) {
      throw new TypeError(`the problem has ${this.nSimulations} simulations`);
    }
    const { results, bytes } = encodeResults(simulations.map(({ result }) => result));
    const input = new TextEncoder().encode(JSON.stringify({ x: point, results }));
    const answer = this.api.json("petab_evaluate", [this.handle], [input, bytes]);
    return {
      llh: number(answer.llh),
      chi2: number(answer.chi2),
      logPrior: number(answer.log_prior),
      logPriors: Object.fromEntries(answer.log_priors.map(([id, value]) => [id, number(value)])),
      unnormLogPosterior: number(answer.unnorm_log_posterior),
      simulated: numbers(answer.simulated),
      sigma: numbers(answer.sigma),
      logLikelihoods: numbers(answer.log_likelihoods),
      failures: answer.failures.map(([simulation, message]) => ({ simulation, message })),
      simulationTable: answer.simulation_table,
    };
  }

  /**
   * Fits the estimated parameters: the maximum likelihood estimate of a problem without priors,
   * the maximum a posteriori estimate of one with, by the optimizers of `sbmlsim-fit` in
   * `compiler.wasm` whose simulations the engine of the problem runs. A fit from the nominal
   * values with the default settings is the fit of `sbmlsim-core petab --fit`.
   *
   * The default uses forward differences, as on the command line. Forward sensitivities
   * integrate the derivatives with the states in one simulation per condition and Jacobian.
   *
   * @param {object} [options]
   * @param {"auto"|"sensitivities"|"differenceQuotient"} [options.jacobian] the method for derivatives
   * @param {number|ArrayLike<number>[]} [options.starts] the points the fits start from, the
   *   values of the estimated parameters, or their number: the nominal values and the points of
   *   `drawStarts(starts - 1, { seed, sampling })`; the nominal values alone without it
   * @param {number|bigint} [options.seed] the seed of the drawn starts (0)
   * @param {"uniform"|"prior"} [options.sampling] how the starts are drawn (since 0.81.0):
   *   uniformly in the space the optimizer searches (`log10` of a parameter of positive
   *   bounds, `"uniform"`, the default), or from the priors of the parameters truncated at
   *   their bounds (`"prior"`), uniformly for a parameter without one
   * @param {string|object} [options.algorithm] the optimizer, trust region reflective
   *   (`"trustRegion"`) by default: the name in camel case of one of `FIT_METHODS` of
   *   `fitproblem.mjs` (`"levenbergMarquardt"`, `"lbfgsb"`, `"tnc"`, `"slsqp"`, `"bobyqa"`,
   *   `"cobyla"`, `"nelderMead"`, `"mads"`, `"cmaEs"`, `"particleSwarm"`, `"direct"`,
   *   `"gbnm"`), or a block of that name with its options in camel case
   *   (`{ differentialEvolution: { seed, population, f, cr, polish } }`,
   *   `{ cmaEs: { seed: 7, population: 12 } }`), see the optimizers of `fit/1`. A generation of
   *   a population (`differentialEvolution`, `cmaEs`, `particleSwarm`, `direct`) is one step
   *   whose simulations run next to each other on the workers; an optimizer refuses a setting
   *   it would ignore
   * @param {number} [options.maxIterations] the iterations of a fit (100)
   * @param {"gaussNewton"|"bfgs"} [options.hessian] the Hessian of the model of the trust
   *   region, the `hessian` of `fit/1`: the Gauss-Newton matrix, the default of
   *   a fit of every parameter, or a BFGS approximation, the default of a hierarchical fit
   * @param {"exact"|"twoDimensional"} [options.subproblem] how the trust region solves the
   *   subproblem of a step, the `subproblem` of `fit/1`: exactly, as scipy, or in the subspace
   *   of the Newton step and the gradient, as fides: the subspace by default with the
   *   Gauss-Newton model, the exact subproblem with the BFGS one
   * @param {number} [options.maxEvaluations] the evaluations of the cost a fit may take, the
   *   `max_evaluations` of `fit/1` (`max_nfev` of the trust region)
   * @param {number} [options.gradientTolerance] the tolerance of the scaled gradient (`gtol`)
   * @param {number} [options.stepTolerance] the relative tolerance of the step (`xtol`)
   * @param {number} [options.costTolerance] the relative tolerance of the cost (`ftol`); each
   *   of the three tolerances is (since 0.41.0) the relative tolerance of the integrator of the
   *   problem, at least `1e-8`, when it is not given, so a fit stops at the noise of its
   *   simulations (`RelativeCostTolerance`, `RelativeParamTolerance`,
   *   `RelativeCostAndParamTolerance`) instead of chasing it
   * @param {number} [options.maxSeconds] the time the fits may take, measured by the page,
   *   after which they stop at the best point they reached
   * @param {AbortSignal} [options.signal] stops the fits at their next step, with the best
   *   point they reached
   * @param {boolean} [options.hierarchical] fits hierarchically (false): the offsets, scalings
   *   and sigmas the problem marks (the column `parameterType` of its parameter table) are
   *   solved in closed form at every evaluation and the optimizer searches the other estimated
   *   parameters, the fit of `sbmlsim-core petab --fit --hierarchical`; `x` holds every
   *   estimated parameter still, the inner ones at their optimum, the ones of the evaluation
   *   the fit ended at. A start which ends where a condition of an inner measurement fails to
   *   integrate is a failed run of that error. The inner parameters of a start are ignored
   * @param {(step: {start: number, step: number, simulations: number, seconds: number,
   *   iteration: number|null, cost: number|null, objective: number|null, done: boolean}) => void} [options.onStep]
   *   called after the simulations of every step of every fit, with the iteration its optimizer
   *   is at once it took them, the `cost` of its point there and the `objective` of PEtab of
   *   that point (`null` before the fit evaluated its start); a step which ends no iteration
   *   reports the iteration of the one before, and the last step of a fit is `done`
   * @returns {Promise<{x: Float64Array, innerParameters: string[], objective: number,
   *   cost: number, iterations: number,
   *   evaluations: number, jacobians: number, status: string, polishStatus: string|null,
   *   simulations: number, seconds: number, start: Float64Array, trace: Float64Array,
   *   runs: object[]}>} the best fit (`innerParameters` the ids of the inner parameters of a
   *   hierarchical fit, empty for a fit of every parameter; `status` one name of the optimizer, of an evolution the
   *   one of its population, `polishStatus` the status of its polish), the one of the
   *   lowest `objective` (the negative log posterior, the negative log-likelihood of a problem
   *   without priors), and every fit as `runs`, in the order of the starts; the `trace` of a
   *   fit is its cost at the start and after every iteration, `iterations + 1` costs; a start
   *   which a failure of the engine other than a failed integration ended is a run of the
   *   status `Failed` at its start, of an infinite objective, an empty trace and the message
   *   of the failure as its `error` (`null` for every other run)
   * @throws {PetabError} when every start failed, with the error of the first
   */
  async fit(options = {}) {
    this.checkOpen();
    const missing = FIT_EXPORTS.filter((name) => this.api.exports[name] === undefined);
    if (missing.length > 0) {
      throw new Error(
        `compiler.wasm does not export ${missing.join(", ")}: it is built without the feature fit`,
      );
    }
    const { starts, seed = 0, sampling = "uniform", maxSeconds, signal, onStep, hierarchical = false, jacobian = "auto", ...rest } =
      options;
    if (typeof hierarchical !== "boolean") throw new TypeError("hierarchical is a boolean");
    if (!["auto", "sensitivities", "differenceQuotient"].includes(jacobian)) {
      throw new TypeError("jacobian must be auto, sensitivities or differenceQuotient");
    }
    const derivative = jacobian === "differenceQuotient" ? "difference_quotient" : jacobian;
    const settings = fitSettings(rest);
    const points = this.starts(starts, seed, sampling);
    const began = performance.now();
    const fits = [];
    try {
      for (const start of points) {
        // the number of the start: the start k of an evolution draws the population of run k
        const input = new TextEncoder().encode(JSON.stringify({ settings, start: Array.from(start), run: fits.length, hierarchical, jacobian: derivative }));
        fits.push({ start, ...this.api.json("petab_fit_open", [this.handle], [input]) });
      }
    } catch (error) {
      for (const { fit } of fits) this.api.exports.petab_fit_close(fit);
      throw error;
    }
    const stopAll = () => {
      for (const { fit } of fits) this.api.exports.petab_fit_stop(fit);
    };
    if (maxSeconds !== undefined && !(maxSeconds >= 0)) {
      throw new TypeError("maxSeconds is a number of seconds");
    }
    // the clock and the signal are read between the steps of the fits, which yield to the
    // page between them, so that its events (a click on stop) are not starved by a fit on the
    // loader, whose simulations do not wait for anything
    let stopped = false;
    const check = () => {
      const late = maxSeconds !== undefined && performance.now() - began >= 1000 * maxSeconds;
      if (!stopped && (signal?.aborted || late)) {
        stopped = true;
        for (const { fit } of fits) this.api.exports.petab_fit_stop(fit);
      }
    };
    try {
      // a start which throws stops the others, whose handles are closed only once they ended
      const running = fits.map((fit, k) =>
        this.run(fit, k, { began, onStep, check }).catch((error) => {
          stopped = true;
          stopAll();
          throw error;
        }),
      );
      const settled = await Promise.allSettled(running);
      const refused = settled.find(({ status }) => status === "rejected");
      if (refused) throw refused.reason;
      const runs = settled.map(({ value }) => value);
      // a failed start is a run of its own; the fit fails when every start does
      if (runs.every(({ error }) => error !== null)) throw new PetabError(runs[0].error);
      const best = runs.reduce((a, b) => (b.objective < a.objective || Number.isNaN(a.objective) ? b : a));
      return { ...best, seconds: (performance.now() - began) / 1000, runs };
    } finally {
      for (const { fit } of fits) this.api.exports.petab_fit_close(fit);
    }
  }

  /**
   * The starts of a fit: the points given, or the nominal values and `starts - 1` points of
   * `drawStarts`.
   *
   * @param {number|ArrayLike<number>[]|undefined} starts the points, their number, or none for
   *   the nominal values
   * @param {number|bigint} [seed] the seed of the drawn points (0)
   * @param {"uniform"|"prior"} [sampling] how they are drawn (`"uniform"`)
   * @returns {Float64Array[]} the starts
   */
  starts(starts, seed = 0, sampling = "uniform") {
    if (starts === undefined) return [this.nominal];
    if (typeof starts === "number") {
      if (!Number.isInteger(starts) || starts < 1) throw new TypeError("starts is a number of starts or a list of points");
      return [this.nominal, ...this.drawStarts(starts - 1, { seed, sampling })];
    }
    if (!Array.isArray(starts) || starts.length === 0) throw new TypeError("starts is a number of starts or a list of points");
    return starts.map((start) => Float64Array.from(this.point(start)));
  }

  /**
   * Points drawn with a seed, the values of the estimated parameters (since 0.81.0): with
   * `sampling` `"uniform"` every parameter uniformly in the space of the fit (`log10` of a
   * parameter of positive bounds), with `"prior"` every parameter with a prior from its prior
   * truncated at its bounds and every other one uniformly. `compiler.wasm` draws them
   * (`Plan::draw_starts` of `sbmlsim-petab`), so a seed gives the points of python
   * (`PetabProblem.draw_starts`) and of the command line to the bit, and the first `k` of
   * `count` points are the `k` points of the seed. The starts of `fit`, and of the chains of
   * `sample`: `problem.sample(problem.drawStarts(8, { sampling: "prior" }))`.
   *
   * @param {number} count the number of points
   * @param {{seed?: number|bigint, sampling?: "uniform"|"prior"}} [options] the seed (0) and
   *   how the points are drawn (`"uniform"`)
   * @returns {Float64Array[]} the points
   * @throws {PetabError} for a parameter drawn uniformly whose bounds are not finite
   */
  drawStarts(count, { seed = 0, sampling = "uniform", ...rest } = {}) {
    this.checkOpen();
    const unknown = Object.keys(rest);
    if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
    if (!Number.isInteger(count) || count < 0) throw new TypeError("count is a number of points");
    if (!START_SAMPLINGS.includes(sampling)) throw new TypeError(`sampling is one of ${START_SAMPLINGS.join(", ")}`);
    const input = stringifyJson({ count, seed: BigInt(seedDigits(seed, "seed")), sampling });
    const answer = this.api.json("petab_draw_starts", [this.handle], [new TextEncoder().encode(input)]);
    return answer.starts.map(numbers);
  }

  /** Runs one fit to its end: asks, simulates on the engine of the problem, tells. */
  async run({ fit, offset, start }, k, { began, onStep, check }) {
    let simulations = 0;
    const shift = number(offset);
    const ask = () => {
      this.checkOpen();
      check();
      return this.api.json("petab_fit_ask", [fit], []);
    };
    let answer = ask();
    for (let step = 1; answer.done === undefined; step += 1) {
      // the simulations of a step run to their end: a fit is stopped between its steps
      const results = await this.engine.simulate(answer.simulate);
      simulations += results.length;
      const encoded = encodeResults(results);
      const input = new TextEncoder().encode(JSON.stringify({ results: encoded.results }));
      const { status, answers } = this.api.call("petab_fit_tell", [fit], [input, encoded.bytes], 2);
      if (status !== 1) throw new PetabError(new TextDecoder().decode(answers[0]) || "petab_fit_tell failed");
      await yieldToHost();
      // the next ask runs the optimizer over the simulations it was told, so it knows where
      // the step took it
      answer = ask();
      const at = answer.done ?? answer;
      const iteration = answer.done?.iterations ?? at.iteration ?? null;
      const cost = at.cost === null || at.cost === undefined ? null : number(at.cost);
      onStep?.({
        start: k,
        step,
        simulations,
        seconds: (performance.now() - began) / 1000,
        iteration,
        cost,
        objective: cost === null ? null : cost - shift,
        done: answer.done !== undefined,
      });
    }
    const done = answer.done;
    return {
      x: numbers(done.x),
      innerParameters: done.inner_parameters,
      objective: number(done.objective),
      cost: number(done.cost),
      offset: shift,
      iterations: done.iterations,
      evaluations: done.evaluations,
      jacobians: done.jacobians,
      status: done.status,
      polishStatus: done.polish_status ?? null,
      simulations,
      start: Float64Array.from(start),
      trace: numbers(done.trace),
      error: done.error ?? null,
    };
  }

  /** Throws for a `compiler.wasm` without the analyses, the feature `fit`. */
  checkAnalyses() {
    this.checkOpen();
    const missing = ANALYSIS_EXPORTS.filter((name) => this.api.exports[name] === undefined);
    if (missing.length > 0) {
      throw new Error(
        `compiler.wasm does not export ${missing.join(", ")}: it is built without the feature fit`,
      );
    }
  }

  /**
   * The profile likelihood of estimated parameters around a point (the nominal values without
   * one, usually the `x` of `fit`), the walk of `sbmlsim-petab` in `compiler.wasm` whose fits
   * the engine of the problem simulates: every point of a profile fits the other parameters
   * again, and a scan ends at the threshold of the confidence level, at a bound or after
   * `maxPoints`. The scans of all parameters walk next to each other, the simulations of their
   * next points on the workers of a pool at once. The answer is the input of `profiles` of
   * `createFitPlots` as it is.
   *
   * @param {ArrayLike<number>} [x] the point, the values of the estimated parameters
   * @param {object} [options]
   * @param {string[]} [options.parameters] the ids to profile, every estimated parameter without
   * @param {number} [options.alpha] the confidence level (0.95)
   * @param {number} [options.degreesOfFreedom] of the chi-squared threshold (1)
   * @param {number} [options.initialStep] the first step in the search space of a parameter
   *   without a standard error (0.1); else the first step is from its standard error
   * @param {number} [options.minStep] the smallest step (0.01)
   * @param {number} [options.maxStep] the largest step (1)
   * @param {number} [options.stepFactor] how the step grows and shrinks (2)
   * @param {number} [options.maxCostFraction] the largest rise of a step, of the threshold (0.2)
   * @param {number} [options.maxPoints] the most points of a scan (50)
   * @param {number} [options.flatness] the rise below which a profile is flat (0.05)
   * @param {boolean} [options.reoptimize] whether every point fits the others again (true)
   * @param {object} [options.optimizer] the settings of the fits of the points, the options
   *   `algorithm`, `maxIterations` and the tolerances of `fit`
   * @param {(point: {parameter: string, upwards: boolean, value: number, objective: number,
   *   converged: boolean, x: Float64Array, scansDone: number, scans: number}) => void} [options.onPoint]
   *   called with every point once it is walked, with the scans done of all
   * @param {AbortSignal} [options.signal] rejects with its reason at the next step
   * @returns {Promise<{threshold: number, minimum: number, level: number, parameters: string[],
   *   x: Float64Array, profiles: object[]}>} every profile with its `values`, `objectives`,
   *   `converged`, `paths` (the point of every value), `interval` (`null` for an end the
   *   profile does not reach) and `identifiability`
   */
  async profile(x, options = {}) {
    const {
      parameters = [],
      alpha,
      degreesOfFreedom,
      initialStep,
      minStep,
      maxStep,
      stepFactor,
      maxCostFraction,
      maxPoints,
      flatness,
      reoptimize,
      optimizer = {},
      onPoint,
      signal,
      ...rest
    } = options;
    const unknown = Object.keys(rest);
    if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
    const walk = {
      alpha,
      degrees_of_freedom: degreesOfFreedom,
      initial_step: initialStep,
      min_step: minStep,
      max_step: maxStep,
      step_factor: stepFactor,
      max_cost_fraction: maxCostFraction,
      max_points: maxPoints,
      flatness,
      reoptimize,
    };
    const settings = Object.fromEntries(Object.entries(walk).filter(([, value]) => value !== undefined));
    const analysis = { profile: { parameters, settings, optimizer: fitSettings(optimizer) } };
    const done = await this.analyze(x, analysis, { onPoint, signal });
    return analysisValue(done.profiles);
  }

  /**
   * The Fisher information at a point (the nominal values without one): `J'J` of the residuals
   * of the data in the space the fit searches the parameters, from the central differences of
   * the simulations, with the covariance,
   * the standard errors, the correlation and the confidence intervals of `level`. The answer
   * is the input of `correlation` of `createFitPlots` as it is.
   *
   * @param {ArrayLike<number>} [x] the point
   * @param {object} [options]
   * @param {number} [options.level] the level of the intervals (0.95)
   * @param {"auto"|"centralDifferences"} [options.jacobian] the central differences either way
   * @param {number} [options.step] the relative step, the cube root of the relative tolerance
   *   of the integrator without
   * @param {number} [options.rankTolerance] the relative tolerance of the spectrum (1e-8)
   * @param {AbortSignal} [options.signal] rejects with its reason at the next step
   * @returns {Promise<{parameters: string[], x: Float64Array, scales: string[], objective: number,
   *   n: number, information: Float64Array[], spectrum: Float64Array, rank: number,
   *   condition: number, covariance: Float64Array[], standardErrors: Float64Array,
   *   correlation: Float64Array[], intervals: Float64Array[], level: number, jacobian: string,
   *   step: number}>} the information, `NaN` for the errors of a parameter it does not determine
   */
  async fisher(x, options = {}) {
    const { level, jacobian = "auto", step, rankTolerance, signal, ...rest } = options;
    const unknown = Object.keys(rest);
    if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
    const jacobians = { auto: "auto", centralDifferences: "central_differences" };
    if (jacobians[jacobian] === undefined) {
      throw new TypeError("Fisher jacobian is auto or centralDifferences");
    }
    const fisher = { jacobian: jacobians[jacobian] };
    if (level !== undefined) fisher.level = level;
    if (step !== undefined) fisher.step = step;
    if (rankTolerance !== undefined) fisher.rank_tolerance = rankTolerance;
    const done = await this.analyze(x, { fisher }, { signal });
    return analysisValue(done.fisher);
  }

  /** Runs an analysis of `compiler.wasm` ask/tell to its answer. */
  async analyze(x, analysis, { onPoint, signal }) {
    this.checkAnalyses();
    signal?.throwIfAborted();
    const input = new TextEncoder().encode(JSON.stringify({ x: this.point(x), analysis }));
    const { analysis: id } = this.api.json("petab_analysis_open", [this.handle], [input]);
    try {
      for (;;) {
        this.checkOpen();
        signal?.throwIfAborted();
        const answer = this.api.json("petab_analysis_ask", [id], []);
        for (const point of answer.points) onPoint?.(analysisValue(point));
        if (answer.done !== undefined) return answer.done;
        let results;
        try {
          results = await this.engine.simulate(answer.simulate, signal);
        } catch (error) {
          signal?.throwIfAborted();
          throw error;
        }
        const encoded = encodeResults(results);
        const told = new TextEncoder().encode(JSON.stringify({ results: encoded.results }));
        const { status, answers } = this.api.call("petab_analysis_tell", [id], [told, encoded.bytes], 2);
        if (status !== 1) {
          throw new PetabError(new TextDecoder().decode(answers[0]) || "petab_analysis_tell failed");
        }
        await yieldToHost();
      }
    } finally {
      this.api.exports.petab_analysis_close(id);
    }
  }

  /**
   * The global sensitivity of the objective and of the simulated values of observables at
   * their measurements over the bounds of the estimated parameters, uniform on the scale the
   * fit searches them (`log10` of a parameter of positive bounds): the design and the
   * estimators of `sbmlsim-sensitivity` in `compiler.wasm`, every point of the design evaluated
   * on the engine of the problem, on the workers of a pool next to each other. The answer of
   * Sobol is the input of `sensitivity` of `createFitPlots` as it is.
   *
   * @param {object} [options]
   * @param {"sobol"|"morris"} [options.method] the first order and total indices of Sobol from
   *   the design of Saltelli, or the elementary effects of Morris (sobol)
   * @param {number} [options.samples] the base samples of Sobol (512, `d + 2` evaluations each)
   *   or the trajectories of Morris (64, `d + 1` evaluations each)
   * @param {number} [options.levels] the levels of the grid of Morris (4)
   * @param {number|bigint} [options.seed] the seed of the design (0)
   * @param {boolean} [options.objective] whether the objective is an output (true)
   * @param {string[]} [options.observables] the observables whose simulated values are outputs
   * @param {number} [options.confLevel] the level of the intervals of the bootstrap (0.95)
   * @param {number} [options.resamples] the resamples of the bootstrap (100)
   * @param {(progress: {done: number, total: number, seconds: number}) => void} [options.onProgress]
   *   called after every batch of evaluated points
   * @param {AbortSignal} [options.signal] rejects with its reason at the next batch
   * @returns {Promise<{parameters: string[], method: string, lower: Float64Array,
   *   upper: Float64Array, scales: string[], evaluations: number, failed: number,
   *   outputs: object[], observables: object[]}>} the indices of every output (`S1`, `ST`,
   *   `S1Sd`, `STSd` and optional `S1Conf`, `STConf` of Sobol, `mu`, `muStar`, `sigma`, `muStarConf` of Morris), an
   *   observable over all its measurements, and of every observable at each of its
   *   measurements, one row per parameter; a point whose simulations failed is `failed`
   */
  async sensitivity(options = {}) {
    const {
      method,
      samples,
      levels,
      seed,
      objective,
      observables,
      confLevel,
      resamples,
      onProgress,
      signal,
      ...rest
    } = options;
    const unknown = Object.keys(rest);
    if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
    this.checkAnalyses();
    signal?.throwIfAborted();
    const fields = { method, samples, levels, seed, objective, observables, conf_level: confLevel, resamples };
    const request = new TextEncoder().encode(
      stringifyJson(Object.fromEntries(Object.entries(fields).filter(([, value]) => value !== undefined))),
    );
    const design = this.api.json("petab_sensitivity_design", [this.handle], [request]);
    const points = design.points;
    const measurements = design.measurements;
    const n = points.length;
    const m = measurements.length;
    const values = new Float64Array(n * (1 + m));
    const began = performance.now();
    const batch = Math.max(1, Math.floor(SENSITIVITY_BATCH / Math.max(1, this.nSimulations)));
    for (let first = 0; first < n; first += batch) {
      this.checkOpen();
      signal?.throwIfAborted();
      const chunk = points.slice(first, first + batch).map((point) => Array.from(point, number));
      const planned = chunk.flatMap((point) => this.requests(point));
      let results;
      try {
        results = await this.engine.simulate(planned, signal);
      } catch (error) {
        signal?.throwIfAborted();
        throw error;
      }
      for (const [k, point] of chunk.entries()) {
        const at = first + k;
        const own = results.slice(k * this.nSimulations, (k + 1) * this.nSimulations);
        const evaluation = this.evaluateSimulations(
          point,
          own.map((result) => ({ result })),
        );
        values[at] = -evaluation.unnormLogPosterior;
        for (const [j, row] of measurements.entries()) values[n + at * m + j] = evaluation.simulated[row];
      }
      onProgress?.({ done: Math.min(n, first + batch), total: n, seconds: (performance.now() - began) / 1000 });
      await yieldToHost();
    }
    this.checkOpen();
    const bytes = bytesOf([values]);
    return analysisValue(this.api.json("petab_sensitivity_indices", [this.handle], [request, bytes]));
  }

  /**
   * The prediction at a point (the nominal values without one): every experiment simulated on
   * `points` times from its start to its last measured time, the measured times and the times
   * of its changes among them, and every observable of its measurements read off it, the `curves` of `observables` of
   * `createFitPlots`.
   *
   * @param {ArrayLike<number>} [x] the point
   * @param {object} [options]
   * @param {number} [options.points] the times of the grid (200)
   * @param {AbortSignal} [options.signal] aborts the simulations not yet done
   * @returns {Promise<{observable: string, experiment: string|null, simulation: number,
   *   time: Float64Array, values: Float64Array, sigma: Float64Array|null, distribution: string|null}[]>} a curve per observable of the
   *   measurements of every simulation
   * @throws {PetabError} for a simulation which failed
   */
  async predict(x, { points, signal, ...rest } = {}) {
    const unknown = Object.keys(rest);
    if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
    this.checkAnalyses();
    const input = { x: this.point(x) };
    if (points !== undefined) input.points = points;
    const planned = this.api.json("petab_predict_requests", [this.handle], [new TextEncoder().encode(JSON.stringify(input))]);
    const results = await this.engine.simulate(planned, signal);
    this.checkOpen();
    const encoded = encodeResults(results);
    const told = new TextEncoder().encode(JSON.stringify({ results: encoded.results }));
    return analysisValue(this.api.json("petab_predict", [this.handle], [told, encoded.bytes]));
  }

  /**
   * Samples the posterior of the problem by Markov chain Monte Carlo (`sample/1`): the samplers
   * of `sbmlsim-mcmc` in `compiler.wasm`, driven ask/tell, whose batches of points the engine
   * of the problem simulates, on the workers of a pool next to each other. The chains sample
   * the space of the fit (`log10` of a parameter of positive bounds) inside the bounds, and the
   * target is the unnormalized log posterior of PEtab, a prior read at the value of its
   * parameter as pyPESTO reads it. A page which simulates as the command line does
   * (`sbmlsim-core petab --sample request.json --browser`) samples its chains to the bit.
   *
   * The method `nuts`, the No-U-Turn sampler, reads the gradient of the log posterior out of
   * the forward sensitivities of the engine: the simulations of its batches (the next leapfrog
   * step of every chain) carry them, a point whose simulations or sensitivities fail is a
   * divergence, and its mass matrix starts at the covariance of the Laplace approximation of
   * the posterior at the first start where it has one. A problem opened with
   * `parameterJacobian` integrates the sensitivities with the analytic `df/dp`.
   *
   * @param {ArrayLike<number>|ArrayLike<number>[]} [x] the start (the nominal values without),
   *   usually the `x` of `fit`, or several starts: one per chain of `adaptiveMetropolis`, one
   *   per chain of a parallel tempering or of `nuts`, the first walkers of an ensemble
   * @param {object} [options]
   * @param {"adaptiveMetropolis"|"parallelTempering"|"adaptiveParallelTempering"|"ensemble"|"nuts"} [options.method]
   *   the sampler (`adaptiveMetropolis`): the adaptive Metropolis algorithm of pyPESTO, its
   *   parallel tempering with fixed or adaptive temperatures, the affine-invariant ensemble
   *   sampler of emcee, or the No-U-Turn sampler, `SAMPLE_METHODS`
   * @param {number} [options.samples] the iterations (1000), each a sample of every chain
   * @param {number|bigint} [options.seed] the seed of the streams of the chains (0)
   * @param {number} [options.zscore] the threshold of the Geweke test of the burn-in (2)
   * @param {number} [options.maxSeconds] the time the sampling may take, measured by the page,
   *   after which it stops with the samples of the iterations it completed
   * @param {{decayConstant?: number, thresholdSample?: number, regFactor?: number,
   *   cov0?: number|number[][], targetAcceptanceRate?: number}} [options.proposal] the adaptive
   *   proposal of the Metropolis chains (0.51, 1, 1e-6, the identity, 0.234), `cov0` in the
   *   space of the sampling
   * @param {{chains?: number, betas?: number[], betaInit?: "betaDecay"|"exponentialDecay",
   *   alpha?: number, maxTemp?: number, exponent?: number, eta?: number, nu?: number,
   *   temperLogPosterior?: boolean}} [options.tempering] the inverse temperatures of a parallel
   *   tempering (4 chains of `betaDecay` of alpha 0.3, `exponentialDecay` of an adaptive one)
   * @param {{walkers?: number, stretch?: number, ball?: number}} [options.ensemble] the walkers of
   *   an ensemble (`2 d + 2`, at least `2 d`), the scale of the stretch move (2) and the half
   *   width of the box around a start they start in, of the width of the bounds (1e-3)
   * @param {{chains?: number, tune?: number, maxDepth?: number, targetAccept?: number,
   *   massMatrix?: "dense"|"diagonal"}} [options.nuts] the No-U-Turn sampler: its chains (4),
   *   the iterations of its adaptation before the samples (500), the depth of the tree of an
   *   iteration (8), the acceptance rate the step size adapts to (0.8) and the mass matrix
   *   (`dense`)
   * @param {(progress: {iterations: number, evaluations: number, seconds: number,
   *   acceptance: Float64Array, x: Float64Array[], logPosterior: Float64Array}) => void} [options.onProgress]
   *   called after the simulations of every batch, with the iterations completed, the
   *   evaluations, and the rate of acceptance, the point (in the space of the sampling) and the
   *   log posterior of every chain before the batch
   * @param {AbortSignal} [options.signal] stops the sampling at its next batch, with the samples
   *   of the iterations it completed
   * @returns {Promise<{method: string, parameters: string[], scales: string[],
   *   lower: Float64Array, upper: Float64Array, chains: {x: Float64Array[], values: Float64Array[],
   *   logPosterior: Float64Array, logPrior: Float64Array, beta: number, acceptance: number}[],
   *   swapRates: Float64Array, iterations: number, evaluations: number, stopped: boolean,
   *   diagnostics: {burnIn: number, burnIns: number[], converged: boolean,
   *   autocorrelation: Float64Array, ess: Float64Array, rhat: Float64Array},
   *   nuts?: {tuned: number, divergences: number[], stepSize: Float64Array, gradients: number[]},
   *   settings: object, seconds: number}>}
   *   the samples of every chain (of a parallel tempering from the posterior up, `beta` 1
   *   first), in the space of the sampling (`x`) and in the units of the model (`values`), a
   *   row per sample, the start first; the rates of the swaps of neighbouring temperatures;
   *   the burn-in of the Geweke test of pyPESTO and the autocorrelation time and effective
   *   sample size of every parameter after it, of the chains of the posterior; of the method
   *   `nuts` what the sampler reports of every chain (`nuts`: the iterations `tuned`, the
   *   `divergences`, the step size at its end and the gradients it evaluated); the settings
   *   with the defaults of the method
   */
  async sample(x, options = {}) {
    const { method, samples, seed, zscore, maxSeconds, proposal, tempering, ensemble, nuts, onProgress, signal, ...rest } =
      options;
    const unknown = Object.keys(rest);
    if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
    this.checkOpen();
    const missing = SAMPLE_EXPORTS.filter((name) => this.api.exports[name] === undefined);
    if (missing.length > 0) {
      throw new Error(`compiler.wasm does not export ${missing.join(", ")}: it is built without the feature petab`);
    }
    if (maxSeconds !== undefined && !(maxSeconds >= 0)) throw new TypeError("maxSeconds is a number of seconds");
    signal?.throwIfAborted();
    const settings = {};
    if (method !== undefined) {
      if (!SAMPLE_METHODS.includes(method)) throw new TypeError(`method is one of ${SAMPLE_METHODS.join(", ")}`);
      settings.method = snakeCase(method);
    }
    if (samples !== undefined) settings.samples = samples;
    if (seed !== undefined) settings.seed = BigInt(seedDigits(seed, "seed"));
    if (zscore !== undefined) settings.zscore = zscore;
    if (maxSeconds !== undefined) settings.max_seconds = maxSeconds;
    if (proposal !== undefined) settings.proposal = sampleBlock(proposal, "proposal");
    if (tempering !== undefined) settings.tempering = sampleBlock(tempering, "tempering");
    if (ensemble !== undefined) settings.ensemble = sampleBlock(ensemble, "ensemble");
    if (nuts !== undefined) settings.nuts = sampleBlock(nuts, "nuts");
    const several = x !== undefined && x !== null && x.length > 0 && typeof x[0] !== "number";
    const starts = several ? Array.from(x, (start) => this.point(start)) : [];
    const input = stringifyJson({ x: several ? null : this.point(x), request: { starts, settings } });
    const { sample: id } = this.api.json("petab_sample_open", [this.handle], [new TextEncoder().encode(input)]);
    const began = performance.now();
    let stopped = false;
    try {
      for (;;) {
        this.checkOpen();
        const late = maxSeconds !== undefined && performance.now() - began >= 1000 * maxSeconds;
        if (!stopped && (signal?.aborted || late)) {
          stopped = true;
          this.api.exports.petab_sample_stop(id);
        }
        const answer = this.api.json("petab_sample_ask", [id], []);
        if (answer.done !== undefined) return sampleValue(answer.done, (performance.now() - began) / 1000);
        // the simulations of a batch run to their end: a sampling is stopped between its batches
        const results = await this.engine.simulate(answer.simulate);
        const encoded = encodeResults(results);
        const told = new TextEncoder().encode(JSON.stringify({ results: encoded.results }));
        const { progress } = this.api.json("petab_sample_tell", [id], [told, encoded.bytes]);
        onProgress?.({
          iterations: progress.iterations,
          evaluations: progress.evaluations,
          seconds: (performance.now() - began) / 1000,
          acceptance: numbers(progress.acceptance),
          x: progress.x.map(numbers),
          logPosterior: numbers(progress.log_posterior),
        });
        await yieldToHost();
      }
    } finally {
      this.api.exports.petab_sample_close(id);
    }
  }

  /**
   * The prediction bands of an ensemble of points of the estimated parameters: every member
   * predicted as `predict` predicts a point, the members simulated in batches of at most `batch`
   * simulations on the engine of the problem (on the workers of a pool next to each other), and
   * every curve summarized at every time by the Rust of `sbmlsim-petab` in `compiler.wasm`: the
   * `median`, the `mean`, the standard deviation `std` (without a correction of the degrees of
   * freedom), the central `bands` of the `levels` and the `quantiles`. Without `weights` the
   * quantiles are the linear ones of numpy, with them its weighted `inverted_cdf`, and the mean
   * and the standard deviation are weighted. With `noise` every curve carries the same summary of
   * the `observation`, the mixture of the noise models of the members around their values. A
   * member whose simulations fail is left out and reported in `failures`. A page which simulates
   * as the batch does gives the answer of `Executor::predict_ensemble` to the bit. The answer is
   * the input of `predictionBands` of `createFitPlots` as it is.
   *
   * @param {ArrayLike<ArrayLike<number>>} members the members, each the values of the estimated
   *   parameters in the units of the model (the `x` of a fit, a point of a profile, the `values`
   *   of a sample), see `ensembleFromSample`, `ensembleFromProfiles` and `ensembleFromRuns`
   * @param {object} [options]
   * @param {number[]} [options.levels] the levels of the central bands, each in (0, 1)
   *   ([0.68, 0.95])
   * @param {number[]} [options.quantiles] further quantiles, each in [0, 1] (none)
   * @param {ArrayLike<number>} [options.weights] the weight of every member, not negative
   *   (equal weights)
   * @param {boolean} [options.noise] whether every curve carries the bands of the observation
   *   (false)
   * @param {number} [options.points] the times of the grid of an experiment (200)
   * @param {number} [options.batch] the most simulations of one batch (1024)
   * @param {(progress: {done: number, total: number, seconds: number}) => void} [options.onProgress]
   *   called after every batch with the members done
   * @param {AbortSignal} [options.signal] rejects with its reason at the next batch
   * @returns {Promise<{parameters: string[], members: number, failures: {member: number,
   *   message: string}[], weighted: boolean, levels: Float64Array, quantiles: Float64Array,
   *   curves: object[], seconds: number}>} a curve per observable of the measurements of every
   *   simulation with its `observable`, `experiment`, `simulation`, `distribution`, `time` and
   *   the summaries `prediction` and `observation` (`null` without `noise`), each with its
   *   `median`, `mean`, `std`, `bands` (`{level, lower, upper}`) and `quantiles` (a row per
   *   quantile)
   */
  async predictEnsemble(members, options = {}) {
    const { levels, quantiles, weights, noise, points, batch, onProgress, signal, ...rest } = options;
    const unknown = Object.keys(rest);
    if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
    this.checkOpen();
    const missing = ENSEMBLE_EXPORTS.filter((name) => this.api.exports[name] === undefined);
    if (missing.length > 0) {
      throw new Error(`compiler.wasm does not export ${missing.join(", ")}: it is built without the feature petab`);
    }
    if (!members || typeof members.length !== "number") throw new TypeError("the members are a list of points");
    signal?.throwIfAborted();
    const settings = {};
    if (levels !== undefined) settings.levels = Array.from(levels);
    if (quantiles !== undefined) settings.quantiles = Array.from(quantiles);
    if (weights !== undefined && weights !== null) settings.weights = Array.from(weights);
    if (noise !== undefined) settings.noise = Boolean(noise);
    if (points !== undefined) settings.points = points;
    if (batch !== undefined) settings.batch = batch;
    const request = { members: Array.from(members, (member) => this.point(member)), settings };
    const input = new TextEncoder().encode(JSON.stringify(request));
    const { ensemble: id, members: total } = this.api.json("petab_ensemble_open", [this.handle], [input]);
    const began = performance.now();
    try {
      for (;;) {
        this.checkOpen();
        signal?.throwIfAborted();
        const answer = this.api.json("petab_ensemble_ask", [id], []);
        if (answer.done !== undefined) return ensembleValue(answer.done, (performance.now() - began) / 1000);
        let results;
        try {
          results = await this.engine.simulate(answer.simulate, signal);
        } catch (error) {
          signal?.throwIfAborted();
          throw error;
        }
        const encoded = encodeResults(results);
        const told = new TextEncoder().encode(JSON.stringify({ results: encoded.results }));
        const { status, answers } = this.api.call("petab_ensemble_tell", [id], [told, encoded.bytes], 2);
        if (status !== 1) {
          throw new PetabError(new TextDecoder().decode(answers[0]) || "petab_ensemble_tell failed");
        }
        onProgress?.({ done: answer.members[1], total, seconds: (performance.now() - began) / 1000 });
        await yieldToHost();
      }
    } finally {
      this.api.exports.petab_ensemble_close(id);
    }
  }

  /**
   * Selects a model among candidates which estimate different parameters (`select/1`, since
   * 0.81.0), as petab-select does: the search of `sbmlsim-petab` in `compiler.wasm`, driven
   * ask/tell, which fits every candidate of a step by a multistart and compares them by an
   * information criterion of their best fits. The simulations of every start of every candidate
   * of a step are asked for at once and run on the workers of a pool next to each other. A page
   * selects the model of the command line which simulates as a page does (`sbmlsim-core petab
   * --select request.json --browser`), with its fits to the tolerance of the optimizer.
   *
   * @param {object} options
   * @param {string|{id: string, petab_yaml?: string, parameters: Object<string, number|"estimate"|(number|"estimate")[]>}[]} options.space
   *   the candidates: the text of a table `model_space.tsv` of petab-select, or subspaces, each
   *   with the values of its parameters, numbers they are fixed at or `"estimate"`; every
   *   combination of the values of a subspace is a model, whose id is the id of the subspace
   *   and the index of the value of every parameter (`"M1-010"`)
   * @param {Object<string, PetabProblem>} [options.problems] the problems the subspaces name
   *   (`model_subspace_petab_yaml`, `petab_yaml`) by those names, opened by the same compiler
   *   (since 0.83.0); a subspace of a name which is none of them selects in this problem
   * @param {"forward"|"backward"|"lateral"|"bruteForce"|"famos"} [options.method] the search
   *   (`forward`), `SELECT_METHODS`
   * @param {"AIC"|"AICc"|"BIC"} [options.criterion] the criterion of the comparison (`AIC`)
   * @param {string|object} [options.start] the model a stepwise search starts at: the id of a
   *   model of the space, or a model of petab-select (`{model_subspace_id, parameters,
   *   criteria, ...}`, its YAML as an object, since 0.83.0); without, the models of the fewest
   *   (forward, FAMoS) or most (backward) estimated parameters
   * @param {{criticalParameterSets?: string[][], swapParameterSets?: string[][],
   *   methodScheme?: {previousMethods: string[]|null, nextMethod: string|null}[],
   *   nReattempts?: number, consecutiveLaterals?: boolean}} [options.famos] the settings of
   *   FAMoS (since 0.83.0), the methods of its scheme of `FAMOS_METHODS`
   * @param {boolean} [options.hierarchical] fits every candidate hierarchically (false, since
   *   0.83.0): the offsets, scalings and sigmas the problem marks are solved in closed form, as
   *   `fit` with `hierarchical`
   * @param {number} [options.threshold] how much a step must lower the criterion (0)
   * @param {number} [options.maxModels] the most models a step may fit (1024)
   * @param {number} [options.maxSteps] the most steps of a stepwise search
   * @param {number} [options.starts] the starts of the fit of a candidate (5): its nominal values
   *   and points drawn with `seed` and `sampling`, as the starts of `fit`
   * @param {number|bigint} [options.seed] the seed of the drawn starts (0)
   * @param {"uniform"|"prior"} [options.sampling] how the starts are drawn: uniformly in the
   *   space of the fit (`"uniform"`) or from the priors (`"prior"`)
   * @param {string|object} [options.algorithm] the optimizer and `maxIterations`,
   *   `maxEvaluations`, `gradientTolerance`, `stepTolerance`, `costTolerance`, as the ones of
   *   `fit`
   * @param {(progress: {step: number, method: string, candidates: string[], fitted: number,
   *   simulations: number, seconds: number}) => void} [options.onProgress] called after the
   *   simulations of every ask, with the step in progress, its method, its candidates, the
   *   candidates fitted before it and the simulations run so far
   * @param {AbortSignal} [options.signal] rejects with its reason at the next ask
   * @returns {Promise<object>} the answer of `select/1` in camel case: every candidate fitted in
   *   the order of the search (`id`, `subspace`, `problem`, `step`, `predecessor`, `parameters`,
   *   `estimated`, `innerParameters`, `x`, `objective`, `nEstimated`, `nMeasurements`,
   *   `nPriors`, `criteria` (`AIC`, `AICc`, `BIC`), `runs`, `error`), the `steps` of the search
   *   with their `method`, the `ranking` of the candidates by the criterion with their Akaike
   *   `weight`, the id of the model `selected`, why the search ended (`stop`: `exhausted`,
   *   `noImprovement`, `noCandidates`, `maxSteps`, `maxModels`, `failed`), whether it was
   *   `hierarchical`, the `fit` of the candidates with the tolerances of the problem and
   *   `seconds`
   */
  async select(options = {}) {
    const {
      space,
      method,
      criterion,
      start,
      threshold,
      maxModels,
      maxSteps,
      starts,
      seed,
      sampling,
      famos,
      hierarchical,
      problems = {},
      onProgress,
      signal,
      ...rest
    } = options;
    this.checkOpen();
    const missing = SELECT_EXPORTS.filter((name) => this.api.exports[name] === undefined);
    if (missing.length > 0) {
      throw new Error(`compiler.wasm does not export ${missing.join(", ")}: it is built without the feature fit`);
    }
    if (space === undefined) throw new TypeError("space is the model space, a table or a list of subspaces");
    const request = { space, fit: { optimizer: fitSettings(rest) } };
    if (method !== undefined) {
      if (!SELECT_METHODS.includes(method)) throw new TypeError(`method is one of ${SELECT_METHODS.join(", ")}`);
      request.method = snakeCase(method);
    }
    if (criterion !== undefined) {
      if (!SELECT_CRITERIA.includes(criterion)) throw new TypeError(`criterion is one of ${SELECT_CRITERIA.join(", ")}`);
      request.criterion = criterion;
    }
    if (start !== undefined) {
      if (typeof start !== "string" && (start === null || typeof start !== "object")) {
        throw new TypeError("start is the id of a model of the space or a model of petab-select");
      }
      request.start = start;
    }
    if (famos !== undefined) request.famos = famosRequest(famos);
    if (hierarchical !== undefined) {
      if (typeof hierarchical !== "boolean") throw new TypeError("hierarchical is a boolean");
      request.hierarchical = hierarchical;
    }
    if (problems === null || typeof problems !== "object") throw new TypeError("problems is an object of problems by their names");
    const others = Object.entries(problems);
    for (const [name, other] of others) {
      if (!(other instanceof PetabProblem) || other.api.exports !== this.api.exports) {
        throw new TypeError(`problems.${name} is no problem of the compiler of this one`);
      }
      other.checkOpen();
    }
    if (threshold !== undefined) request.threshold = threshold;
    if (maxModels !== undefined) request.max_models = maxModels;
    if (maxSteps !== undefined) request.max_steps = maxSteps;
    if (starts !== undefined) request.fit.starts = starts;
    if (seed !== undefined) request.fit.seed = BigInt(seedDigits(seed, "seed"));
    if (sampling !== undefined) {
      if (!START_SAMPLINGS.includes(sampling)) throw new TypeError(`sampling is one of ${START_SAMPLINGS.join(", ")}`);
      request.fit.sampling = sampling;
    }
    signal?.throwIfAborted();
    const named = others.map(([name, other]) => ({ name, handle: other.handle }));
    const input = new TextEncoder().encode(stringifyJson({ request, problems: named }));
    const { select: id } = this.api.json("petab_select_open", [this.handle], [input]);
    const engines = [this.engine, ...others.map(([, other]) => other.engine)];
    const began = performance.now();
    let simulations = 0;
    try {
      for (;;) {
        this.checkOpen();
        signal?.throwIfAborted();
        const answer = this.api.json("petab_select_ask", [id], []);
        if (answer.done !== undefined) return selectValue(answer.done, (performance.now() - began) / 1000);
        let results;
        try {
          results = await simulateOn(engines, answer.simulate, signal);
        } catch (error) {
          signal?.throwIfAborted();
          throw error;
        }
        simulations += results.length;
        const encoded = encodeResults(results);
        const told = new TextEncoder().encode(JSON.stringify({ results: encoded.results }));
        const { status, answers } = this.api.call("petab_select_tell", [id], [told, encoded.bytes], 2);
        if (status !== 1) throw new PetabError(new TextDecoder().decode(answers[0]) || "petab_select_tell failed");
        const { step, method: moved, candidates, fitted } = answer.progress;
        onProgress?.({
          step,
          method: moved === null ? null : camel(moved),
          candidates,
          fitted,
          simulations,
          seconds: (performance.now() - began) / 1000,
        });
        await yieldToHost();
      }
    } finally {
      this.api.exports.petab_select_close(id);
    }
  }

  /** Drops the problem, its plan in `compiler.wasm` and its models in the engine. */
  close() {
    if (this.closed) return;
    this.closed = true;
    this.api.exports.petab_close(this.handle);
    this.engine.close();
  }
}

/**
 * The results of the simulations of the problems of a selection in their order: every one on
 * the engine of its problem (`problem` 0 the problem of the selection), the ones of the
 * problems next to each other.
 */
async function simulateOn(engines, simulate, signal) {
  if (engines.length === 1) return engines[0].simulate(simulate, signal);
  const groups = engines.map(() => []);
  simulate.forEach((simulation, k) => groups[simulation.problem ?? 0].push(k));
  const parts = await Promise.all(
    groups.map((indices, p) =>
      indices.length === 0
        ? []
        : engines[p].simulate(
            indices.map((k) => ({ model: simulate[k].model, request: simulate[k].request })),
            signal,
          ),
    ),
  );
  const results = new Array(simulate.length);
  groups.forEach((indices, p) => indices.forEach((k, j) => (results[k] = parts[p][j])));
  return results;
}

/** The settings of FAMoS of `select/1` of the option `famos` of `select`, in camel case. */
function famosRequest(famos) {
  if (famos === null || typeof famos !== "object" || Array.isArray(famos)) throw new TypeError("famos is an object");
  const { criticalParameterSets, swapParameterSets, methodScheme, nReattempts, consecutiveLaterals, ...unknown } = famos;
  const extra = Object.keys(unknown);
  if (extra.length > 0) throw new TypeError(`famos has no option ${extra.join(", ")}`);
  const method = (name) => {
    if (name === null) return null;
    if (!FAMOS_METHODS.includes(name)) throw new TypeError(`a method of famos.methodScheme is one of ${FAMOS_METHODS.join(", ")} or null`);
    return snakeCase(name);
  };
  const out = {};
  if (criticalParameterSets !== undefined) out.critical_parameter_sets = criticalParameterSets;
  if (swapParameterSets !== undefined) out.swap_parameter_sets = swapParameterSets;
  if (methodScheme !== undefined) {
    if (!Array.isArray(methodScheme)) throw new TypeError("famos.methodScheme is a list of rules");
    out.method_scheme = methodScheme.map(({ previousMethods, nextMethod }) => ({
      previous_methods: previousMethods === null ? null : previousMethods.map(method),
      next_method: method(nextMethod),
    }));
  }
  if (nReattempts !== undefined) out.n_reattempts = nReattempts;
  if (consecutiveLaterals !== undefined) out.consecutive_laterals = consecutiveLaterals;
  return out;
}

/** The name of `fit/1` of a name in camel case: `nelderMead` is `nelder_mead`. */
function snakeCase(name) {
  return name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);
}

/** The name in camel case of a name of `fit/1`: `nelder_mead` is `nelderMead`. */
function camelCase(name) {
  return name.replace(/_([a-z])/g, (_, letter) => letter.toUpperCase());
}

/**
 * The `algorithm` of `sbmlsim_fit::Settings` of the option `algorithm` of `fit`: the name of an
 * optimizer of `FIT_METHODS` in camel case, or a block of that name with its options in camel
 * case (`{ cmaEs: { seed: 7, population: 12 } }`).
 */
function fitAlgorithm(algorithm) {
  const names = Object.keys(FIT_METHODS).map(camelCase);
  const known = `algorithm is one of ${names.join(", ")}, or a block of one of them with its options`;
  let name = algorithm;
  let options = {};
  if (typeof algorithm !== "string") {
    const keys = algorithm !== null && typeof algorithm === "object" ? Object.keys(algorithm) : [];
    if (keys.length !== 1) throw new TypeError(known);
    [name] = keys;
    options = algorithm[name] ?? {};
    if (typeof options !== "object" || Array.isArray(options)) {
      throw new TypeError(`the options of the algorithm ${name} are an object`);
    }
  }
  const method = FIT_METHODS[snakeCase(name)];
  if (method === undefined || camelCase(snakeCase(name)) !== name) throw new TypeError(known);
  const block = {};
  for (const [key, value] of Object.entries(options)) {
    const field = snakeCase(key);
    if (!method.options.includes(field) || camelCase(field) !== key) {
      const own = method.options.map(camelCase);
      throw new TypeError(
        `the algorithm ${name} has no option ${key}; its options are ${own.length > 0 ? own.join(", ") : "none"}`,
      );
    }
    block[field] = value;
  }
  // a block without options is the name, as the batch writes it
  return Object.keys(block).length > 0 ? { [snakeCase(name)]: block } : snakeCase(name);
}

/** A block of the settings of `sample/1` from the options of `sample` in camel case. */
function sampleBlock(options, name) {
  if (options === null || typeof options !== "object" || Array.isArray(options)) {
    throw new TypeError(`${name} is an object of its options`);
  }
  const block = {};
  for (const [key, value] of Object.entries(options)) {
    if (value === undefined) continue;
    if (key === "betaInit") block.beta_init = snakeCase(value);
    else if (key === "cov0" && typeof value !== "number") block.cov0 = Array.from(value, (row) => Array.from(row));
    else if (key === "betas") block.betas = Array.from(value);
    else if (key === "massMatrix") block.mass_matrix = snakeCase(value);
    else block[snakeCase(key)] = value;
  }
  return block;
}

/** The settings of `sample/1` in camel case, the names of a method and of a spacing as well. */
function sampleSettingsValue(value) {
  if (Array.isArray(value) || value === null || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, item]) => [
      camel(key),
      key === "method" || key === "beta_init" || key === "mass_matrix" ? camel(item) : sampleSettingsValue(item),
    ]),
  );
}

/** The answer of `sample` of the samples of `petab_sample_ask`, its `seconds` the page's. */
export function sampleValue(done, seconds) {
  const diagnostics = done.diagnostics;
  const nuts =
    done.nuts === undefined || done.nuts === null
      ? {}
      : {
          nuts: {
            tuned: done.nuts.tuned,
            divergences: done.nuts.divergences,
            stepSize: numbers(done.nuts.step_size),
            gradients: done.nuts.gradients,
          },
        };
  return {
    method: camel(done.method),
    parameters: done.parameters,
    scales: done.scales,
    lower: numbers(done.lower),
    upper: numbers(done.upper),
    chains: done.chains.map((chain, k) => ({
      x: chain.x.map(numbers),
      values: done.values[k].map(numbers),
      logPosterior: numbers(chain.log_posterior),
      logPrior: numbers(chain.log_prior),
      beta: number(chain.beta),
      acceptance: number(chain.acceptance),
    })),
    swapRates: numbers(done.swap_rates),
    iterations: done.iterations,
    evaluations: done.evaluations,
    stopped: done.stopped,
    diagnostics: {
      burnIn: diagnostics.burn_in,
      burnIns: diagnostics.burn_ins,
      converged: diagnostics.converged,
      autocorrelation: numbers(diagnostics.autocorrelation),
      ess: numbers(diagnostics.ess),
      // a store of an engine before the diagnostic has none
      rhat: numbers(diagnostics.rhat ?? []),
    },
    ...nuts,
    settings: sampleSettingsValue(done.settings),
    seconds,
  };
}

/** A summary of an ensemble with its numbers, see `PetabProblem.predictEnsemble`. */
function summaryValue(summary) {
  if (summary === null || summary === undefined) return null;
  return {
    median: numbers(summary.median),
    mean: numbers(summary.mean),
    std: numbers(summary.std),
    bands: summary.bands.map((band) => ({
      level: number(band.level),
      lower: numbers(band.lower),
      upper: numbers(band.upper),
    })),
    quantiles: summary.quantiles.map(numbers),
  };
}

/** The bands of an ensemble with their numbers, see `PetabProblem.predictEnsemble`. */
export function ensembleValue(done, seconds) {
  return {
    parameters: done.parameters,
    members: done.members,
    failures: done.failures.map(([member, message]) => ({ member, message })),
    weighted: done.weighted,
    levels: numbers(done.levels),
    quantiles: numbers(done.quantiles),
    curves: done.curves.map((curve) => ({
      observable: curve.observable,
      experiment: curve.experiment,
      simulation: curve.simulation,
      distribution: curve.distribution,
      time: numbers(curve.time),
      prediction: summaryValue(curve.prediction),
      observation: summaryValue(curve.observation),
    })),
    seconds,
  };
}

/**
 * The members of an ensemble from the samples of `PetabProblem.sample`: the samples in the units
 * of the model (`values`, not `x` of the space of the sampling) of the chains of the posterior
 * (those of `beta` 1, not the hotter chains of a tempering), without the first `burnIn` samples
 * of every chain and then every `thin`-th sample, chain after chain.
 *
 * @param {{chains: {values: ArrayLike<number>[], beta: number}[], diagnostics: {burnIn: number}}} answer
 *   the answer of `sample`
 * @param {object} [options]
 * @param {number} [options.burnIn] the samples of every chain to drop, the `burnIn` of the
 *   diagnostics (the Geweke test) without
 * @param {number} [options.thin] keep every `thin`-th sample after the burn-in (1)
 * @returns {Float64Array[]} the members
 */
export function ensembleFromSample(answer, { burnIn, thin = 1, ...rest } = {}) {
  const unknown = Object.keys(rest);
  if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
  if (!Number.isInteger(thin) || thin < 1) throw new TypeError("a thinning keeps every n-th sample, n >= 1");
  const skip = burnIn ?? answer.diagnostics.burnIn;
  if (!Number.isInteger(skip) || skip < 0) throw new TypeError("the burn-in is a number of samples");
  const members = [];
  for (const chain of answer.chains) {
    if (chain.beta !== 1) continue;
    for (let k = skip; k < chain.values.length; k += thin) members.push(Float64Array.from(chain.values[k]));
  }
  return members;
}

/**
 * The members of an ensemble from the profile likelihood of `PetabProblem.profile`: the point of
 * the analysis and every point of the profiles (`paths`) whose objective is at most `threshold`,
 * each once, the points of the confidence region of the level of the profiles.
 *
 * @param {{threshold: number, minimum: number, x: ArrayLike<number>, profiles: {objective: number,
 *   objectives: ArrayLike<number>, paths: ArrayLike<number>[]}[]}} profiles the answer of `profile`
 * @param {object} [options]
 * @param {number} [options.threshold] the largest objective of a member, the `threshold` of the
 *   profiles without
 * @returns {Float64Array[]} the members
 */
export function ensembleFromProfiles(profiles, { threshold, ...rest } = {}) {
  const unknown = Object.keys(rest);
  if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
  const limit = threshold ?? profiles.threshold;
  const members = [];
  const seen = new Set();
  const add = (point) => {
    const member = Float64Array.from(point);
    const key = Array.from(member).join(",");
    if (seen.has(key)) return;
    seen.add(key);
    members.push(member);
  };
  const atX = profiles.profiles.length > 0 ? profiles.profiles[0].objective : profiles.minimum;
  if (atX <= limit) add(profiles.x);
  for (const profile of profiles.profiles) {
    for (let k = 0; k < profile.paths.length; k += 1) {
      const objective = profile.objectives[k];
      if (Number.isFinite(objective) && objective <= limit) add(profile.paths[k]);
    }
  }
  return members;
}

/**
 * The members of an ensemble from the runs of a multistart (`runs` of `PetabProblem.fit`): the
 * final points `x` of the runs whose `objective` is finite and at most `delta` above the best
 * one, from the best one up. `delta` is, as pyPESTO's `rel_cutoff`, an objective: half the
 * chi-squared quantile of a level, 1.92 for a pointwise 95 % region. With `converged`, only the
 * runs whose optimizer converged (a `status` of `FIT_CONVERGED` of `fitproblem.mjs`) are
 * members, and the best one is the best of them.
 *
 * @param {{x: ArrayLike<number>, objective: number, status?: string}[]} runs the runs
 * @param {object} [options]
 * @param {number} [options.delta] how far above the best objective a member may be (every run
 *   of a finite objective without)
 * @param {boolean} [options.converged] whether only the runs whose optimizer converged are
 *   members (false)
 * @returns {Float64Array[]} the members
 */
export function ensembleFromRuns(runs, { delta = Infinity, converged = false, ...rest } = {}) {
  const unknown = Object.keys(rest);
  if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
  if (typeof converged !== "boolean") throw new TypeError("converged is a boolean");
  const finite = runs.filter(
    (run) => run.x && Number.isFinite(run.objective) && (!converged || FIT_CONVERGED.includes(run.status)),
  );
  if (finite.length === 0) return [];
  const best = Math.min(...finite.map((run) => run.objective));
  return finite
    .filter((run) => run.objective - best <= delta)
    .sort((a, b) => a.objective - b.objective)
    .map((run) => Float64Array.from(run.x));
}

/** The settings of an optimizer of `fit/1` in camel case, the names of an algorithm as well. */
function fitSettingsValue(value) {
  if (typeof value === "string") return camelCase(value);
  if (Array.isArray(value) || value === null || typeof value !== "object") return value;
  return Object.fromEntries(Object.entries(value).map(([key, item]) => [camelCase(key), fitSettingsValue(item)]));
}

/**
 * The answer of `select` of the answer of `select/1` (of `petab_select_ask` and of a store of
 * results), its `seconds` the page's.
 */
export function selectValue(done, seconds) {
  const criteria = (values) => ({ AIC: number(values.AIC), AICc: number(values.AICc), BIC: number(values.BIC) });
  return {
    method: camel(done.method),
    criterion: done.criterion,
    threshold: number(done.threshold),
    hierarchical: done.hierarchical ?? false,
    candidates: done.candidates.map((candidate) => ({
      id: candidate.id,
      subspace: candidate.subspace,
      problem: candidate.problem ?? null,
      step: candidate.step,
      predecessor: candidate.predecessor,
      parameters: candidate.parameters,
      estimated: candidate.estimated,
      innerParameters: candidate.inner_parameters ?? [],
      x: numbers(candidate.x),
      objective: number(candidate.objective),
      nEstimated: candidate.n_estimated,
      nMeasurements: candidate.n_measurements,
      nPriors: candidate.n_priors,
      criteria: criteria(candidate.criteria),
      runs: candidate.runs.map((run) => ({
        start: run.start,
        objective: number(run.objective),
        status: run.status,
        iterations: run.iterations,
        evaluations: run.evaluations,
        x: numbers(run.x),
        error: run.error,
      })),
      error: candidate.error,
    })),
    steps: done.steps.map((step) => ({ ...step, method: step.method == null ? null : camel(step.method) })),
    ranking: done.ranking.map(({ id, criterion, delta, weight }) => ({
      id,
      criterion: number(criterion),
      delta: number(delta),
      weight: number(weight),
    })),
    selected: done.selected,
    stop: camel(done.stop),
    fit: {
      starts: done.fit.starts,
      seed: done.fit.seed,
      sampling: done.fit.sampling,
      optimizer: fitSettingsValue(done.fit.optimizer),
    },
    seconds,
  };
}

/** The kinds of the tables of a problem of PEtab v2, as `problem.tables` names them. */
const TABLE_KINDS = ["conditions", "experiments", "observables", "measurements", "parameters", "mappings"];

/** The tables of the summary of `petab_open` with every row as an object by its columns. */
function tablesOf(tables) {
  const out = { yaml: tables.yaml };
  for (const kind of TABLE_KINDS) {
    const { columns, rows } = tables[kind];
    out[kind] = {
      columns,
      rows: rows.map((cells) => Object.fromEntries(columns.map((column, k) => [column, cells[k]]))),
    };
  }
  return out;
}

/** The settings of `sbmlsim_fit::Settings` from the options of `fit`. */
function fitSettings({
  algorithm,
  maxIterations,
  maxEvaluations,
  gradientTolerance,
  stepTolerance,
  costTolerance,
  hessian,
  subproblem,
  ...rest
}) {
  const unknown = Object.keys(rest);
  if (unknown.length > 0) throw new TypeError(`unknown options ${unknown.join(", ")}`);
  const settings = {};
  if (algorithm !== undefined) settings.algorithm = fitAlgorithm(algorithm);
  if (hessian !== undefined) {
    if (hessian !== "gaussNewton" && hessian !== "bfgs") {
      throw new TypeError(`hessian is "gaussNewton" or "bfgs", not ${JSON.stringify(hessian)}`);
    }
    settings.hessian = snakeCase(hessian);
  }
  if (subproblem !== undefined) {
    if (subproblem !== "exact" && subproblem !== "twoDimensional") {
      throw new TypeError(`subproblem is "exact" or "twoDimensional", not ${JSON.stringify(subproblem)}`);
    }
    settings.subproblem = snakeCase(subproblem);
  }
  if (maxIterations !== undefined) settings.max_iterations = maxIterations;
  if (maxEvaluations !== undefined) settings.max_evaluations = maxEvaluations;
  if (gradientTolerance !== undefined) settings.gradient_tolerance = gradientTolerance;
  if (stepTolerance !== undefined) settings.step_tolerance = stepTolerance;
  if (costTolerance !== undefined) settings.cost_tolerance = costTolerance;
  return settings;
}

/**
 * The fields of the answers of the analyses which are numbers: a number, the numbers of an array
 * (a `Float64Array`, a plain array where one is `null`) or the rows of a matrix.
 */
const NUMERIC = new Set([
  "threshold", "minimum", "level", "x", "values", "objectives", "paths", "value", "objective",
  "lower", "upper", "interval", "information", "spectrum", "condition", "covariance",
  "standard_errors", "correlation", "intervals", "step", "times", "time", "S1", "ST", "S1_conf",
  "ST_conf", "S1_sd", "ST_sd", "mu", "mu_star", "sigma", "mu_star_conf",
]);

/** The numbers of a numeric field of an answer. */
function numeric(value) {
  if (value === null) return null;
  if (!Array.isArray(value)) return number(value);
  if (value.some((item) => Array.isArray(item))) return value.map(numeric);
  if (value.includes(null)) return value.map((item) => (item === null ? null : number(item)));
  return numbers(value);
}

/** An answer of an analysis with its keys in camelCase (`standardErrors`, `S1Conf`) and its numbers. */
export function analysisValue(value) {
  if (Array.isArray(value)) return value.map(analysisValue);
  if (value === null || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, item]) => [camel(key), NUMERIC.has(key) ? numeric(item) : analysisValue(item)]),
  );
}

/** Gives the event loop of the host a turn: `scheduler.yield` of a browser, else a macrotask. */
function yieldToHost() {
  // `scheduler.yield()` resumes its continuation before the other tasks of the queue, which is
  // what a fit on the thread of a page wants: the click which stops it is handled first and the
  // fit goes on without waiting behind everything else that queued meanwhile. A fit in a worker
  // is told to stop by a `message`, which is one of those other tasks, so a fit which only ever
  // yielded that way would starve the very message that stops it. Every MACROTASK_MS the yield
  // is a macrotask instead, which lets the queue through, at most one such yield per 50 ms.
  //
  // The fits of several starts run side by side on this thread, each yielding between its
  // steps. Every one of them waits for the same macrotask until it has run: a fit which went on
  // by continuations while another waited for a macrotask would keep the queue of continuations
  // from ever running empty, and the host would get its turn only once the other fits ended.
  if (pendingMacrotask !== null) return pendingMacrotask;
  const now = performance.now();
  if (typeof globalThis.scheduler?.yield === "function" && now - lastMacrotask < MACROTASK_MS) {
    return globalThis.scheduler.yield();
  }
  lastMacrotask = now;
  pendingMacrotask = macrotask().finally(() => {
    pendingMacrotask = null;
  });
  return pendingMacrotask;
}

/**
 * A turn of the task queue which no timer clamps. A timeout of 0 waits at least 1 ms in Node and
 * 4 ms in a browser once timeouts nest, longer than the simulations of a batch of a small problem,
 * so an analysis which yielded by a timeout after every batch waited more than it simulated.
 * `setImmediate` of Node runs once the events which are due have run, and a message to a channel
 * of its own is a task of the queue of a browser behind the ones queued before it.
 */
function macrotask() {
  if (typeof globalThis.setImmediate === "function") {
    return new Promise((resolve) => globalThis.setImmediate(resolve));
  }
  if (typeof globalThis.MessageChannel === "function") {
    return new Promise((resolve) => {
      const { port1, port2 } = new MessageChannel();
      port1.onmessage = () => {
        port1.close();
        resolve();
      };
      port2.postMessage(null);
    });
  }
  return new Promise((resolve) => setTimeout(resolve, 0));
}

/** How long a fit may go without a macrotask, in milliseconds. */
const MACROTASK_MS = 50;

/** When a yield of this thread last let the task queue of its host through. */
let lastMacrotask = 0;

/** The macrotask every yield of this thread waits for until it has run, `null` without one. */
let pendingMacrotask = null;

/** The engine of a problem on the thread of the caller: an instance of the loader per model. */
class RuntimeEngine {
  constructor(runtime, compiled) {
    this.runtime = runtime;
    this.compiled = compiled;
    this.instances = [];
  }

  async open() {
    for (const { wasm, description } of this.compiled) {
      this.instances.push(await this.runtime.instantiate(wasm, description));
    }
  }

  async simulate(planned, signal) {
    const results = [];
    for (const { model, request } of planned) {
      signal?.throwIfAborted();
      let instance = this.instances[model];
      if (instance.trapped) {
        // an instance which trapped is not used again: a new one of the same model
        const { wasm, description } = this.compiled[model];
        instance = await this.runtime.instantiate(wasm, description);
        this.instances[model] = instance;
      }
      try {
        results.push(instance.simulate(request));
      } catch (error) {
        if (!isFailure(error)) throw error;
        results.push({ error: error.message, kind: error.kind });
      }
    }
    return results;
  }

  close() {
    this.instances = [];
  }
}

/** The engine of a problem on a pool of workers: the models added to the pool. */
class PoolEngine {
  constructor(pool, compiled) {
    this.pool = pool;
    this.compiled = compiled;
    const id = nextPoolKey;
    nextPoolKey += 1;
    this.keys = compiled.map((_, k) => `petab-${id}-${k}`);
  }

  async open() {
    for (const [k, { wasm, description }] of this.compiled.entries()) {
      await this.pool.addModel(this.keys[k], wasm, description);
    }
  }

  async simulate(planned, signal) {
    // the slots of the pool are shared by every caller of it, so the starts of a fit, which
    // simulate at once, take their turns in its queue instead of overflowing it
    const slots = simulationSlots(this.pool, POOL_WINDOW);
    return Promise.all(
      planned.map(({ model, request }) =>
        slots.run(async () => {
          try {
            return await this.pool.simulate(this.keys[model], request, { signal });
          } catch (error) {
            if (!isFailure(error)) throw error;
            return { error: error.message, kind: error.kind };
          }
        }, signal),
      ),
    );
  }

  close() {
    for (const key of this.keys) {
      try {
        this.pool.removeModel(key);
      } catch {
        // a pool closed before the problem
      }
    }
  }
}

/**
 * Opens a problem of PEtab v2 from the contents of its files.
 *
 * @param {object} options
 * @param {object} options.compiler a compiler of `compile.mjs` whose `compiler.wasm` is built
 *   with the feature `petab` (the default), which reads, plans and evaluates the problem
 * @param {object} [options.runtime] a runtime of `loader.mjs`, which simulates on the thread of
 *   the caller
 * @param {object} [options.pool] a pool of `pool.mjs`, which simulates on its workers; one of
 *   `runtime` and `pool`
 * @param {Record<string, string|BufferSource>|Map<string, string|BufferSource>} options.files
 *   the files of the problem by the names its YAML file and its tables give them: the YAML
 *   file, the tables and the SBML of the models, as text or as the bytes of their UTF-8
 * @param {string} [options.yaml] the name of the YAML file, without it the one file of `.yaml`
 *   or `.yml`
 * @param {{parameterJacobian?: boolean, relativeTolerance?: number, absoluteTolerance?: number, dataAtChange?: "after"|"before", extension?: "read"|"ignore", seed?: bigint|number}} [options.options]
 *   the tolerances of the integrator, the state a measurement at a change reads and whether
 *   the extension of sbmlsim is read, as `sbmlsim_core.petab.Problem.from_files` takes them, and
 *   the seed of the draws of distrib of the models (every simulation of the plan drawing from the
 *   child seed of its index). Set parameterJacobian to compile analytic parameter derivatives.
 * @returns {Promise<PetabProblem>} the problem, its models compiled and loaded
 * @throws {PetabError} for a problem which is not read, planned or compiled
 */
export async function openPetab({ compiler, runtime, pool, files, yaml, options = {} }) {
  const api = new Interface(compiler);
  if ((runtime === undefined) === (pool === undefined)) {
    throw new TypeError("openPetab simulates with a runtime or a pool, one of them");
  }
  if (!files || typeof files !== "object") throw new TypeError("openPetab needs the files");
  const entries = files instanceof Map ? [...files.entries()] : Object.entries(files);
  const texts = Object.create(null);
  const binary = [];
  const chunks = [];
  let length = 0;
  for (const [name, content] of entries) {
    if (/\.h(?:df)?5$/i.test(name) && (content instanceof ArrayBuffer || ArrayBuffer.isView(content))) {
      const bytes = content instanceof ArrayBuffer
        ? new Uint8Array(content)
        : new Uint8Array(content.buffer, content.byteOffset, content.byteLength);
      binary.push([name, bytes.length]);
      chunks.push(bytes);
      length += bytes.length;
    } else {
      texts[name] = fileText(name, content);
    }
  }
  const optionsText = openOptions(options);
  // Keep the text-only wire format compatible with older compiler modules.
  const name = JSON.stringify(yamlName(entries.map(([name]) => name), yaml));
  const tail = binary.length ? `,"binary":${JSON.stringify(binary)}` : "";
  const header = new TextEncoder().encode(`{"yaml":${name},"files":${JSON.stringify(texts)},"options":${optionsText}${tail}}`);
  let request = header;
  if (binary.length) {
    request = new Uint8Array(header.length + 1 + length);
    request.set(header);
    let offset = header.length + 1;
    for (const chunk of chunks) {
      request.set(chunk, offset);
      offset += chunk.length;
    }
  }
  const summary = api.json("petab_open", [], [request]);
  const compiled = [];
  try {
    for (let k = 0; k < summary.models.length; k += 1) {
      const { status, answers } = api.call("petab_model", [summary.handle, k], [], 4);
      const text = new TextDecoder().decode(answers[0]);
      if (status !== 1) throw new PetabError(text || `the model ${summary.models[k]} does not compile`);
      compiled.push({ wasm: answers[1], description: JSON.parse(text) });
    }
    const engine = runtime !== undefined ? new RuntimeEngine(runtime, compiled) : new PoolEngine(pool, compiled);
    try {
      await engine.open();
    } catch (error) {
      engine.close();
      throw error;
    }
    return new PetabProblem(api, summary, engine);
  } catch (error) {
    api.exports.petab_close(summary.handle);
    throw error;
  }
}
