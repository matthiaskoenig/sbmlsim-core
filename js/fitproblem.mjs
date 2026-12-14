// The requests `fit/1` of a fit of sbmlsim planned in `compiler.wasm` (since 0.48.0), the
// planner of `sbmlsim-fitproblem` which `sbmlsim_core.fitproblem` of python calls as well.
//
//   import { createCompiler } from "./compile.mjs";
//   import { build, compileFitModel } from "./fitproblem.mjs";
//   const compiler = await createCompiler({ compiler: bytes });
//   const { cost, evaluation } = build(document, { model: sbml }, { compiler });
//   const fitModel = compileFitModel(document, { model: sbml }, { compiler });
//
// A document is the object (or the JSON text) of `fitproblem/1`; a model is given by its id as
// its SBML, which the planner compiles, or as `{sbml, description}` with the description
// `model/2` of its compiled model. `build` gives the request of the cost (the training data)
// and of the evaluation (every evaluated mapping; `null`, with `evaluation_error` the `kind`
// and `message` of why, where a validation or outlier mapping is no curve of a request, whose
// residuals a host evaluates itself), each `{request, rows, mappings, priors, models}`: the request `fit/1` as its JSON has it (an infinite noise `"inf"`), the position in
// the residual vector of every row of the request, where every mapping is in it, the number of
// the rows of the priors and what the model of the fit of every model adds to its SBML.
// `compileFitModel` gives the compiled model of the fit (`{wasm, description}`), the model the
// engine loads for a request, so a page writes no SBML. A problem the engine does not fit
// throws `FitProblemError` of the kind `gap` with the gaps of sbmlsim. `fitRequest` runs the fit
// of a request ask/tell, the optimizer in `compiler.wasm` and the simulations and the observables
// of the host (sbmlsim's `Custom`) in the page; `fit.mjs` fits a document and runs its analyses,
// as `fit` of python does.
//
// Plain ECMAScript without dependencies and without APIs of Node.

import {
  answerNumber,
  askTell,
  callHandle,
  callJson,
  documentInput,
  parseJson,
  seedDigits,
  stringifyJson,
  withSeed,
} from "./calls.mjs";

/** The contract of the document of a fit of sbmlsim. */
export const FITPROBLEM_CONTRACT = "fitproblem/1.2";

/**
 * The statuses of a run of a fit which converged, scipy's `success` (`sbmlsim_core.FIT_CONVERGED`
 * of python, `sbmlsim_fit::CONVERGED`): the trust region at its `gtol`, `ftol`, `xtol` or both of
 * the latter, a differential evolution whose population converged, and the convergence tests of
 * the optimizers of basin.
 */
export const FIT_CONVERGED = Object.freeze([
  "SolverConverged",
  "RelativeCostTolerance",
  "RelativeParamTolerance",
  "RelativeCostAndParamTolerance",
  "PopulationConverged",
  "GradientTolerance",
  "RelativeGradientTolerance",
  "ProjectedGradientTolerance",
  "ParamTolerance",
  "CostTolerance",
  "SimplexTolerance",
  "CmaEsTolerance",
  "RhoTolerance",
  "MeshTolerance",
]);

/**
 * The optimizers of a fit by their name in `fit/1` (`sbmlsim_core.FIT_METHODS` of python,
 * `sbmlsim_fit::METHODS`): the `kind` of an optimizer (`least_squares`, `gradient`,
 * `derivative_free` or `global`), the fields of the settings it reads, its own options, whether
 * it uses the start of a run and whether it needs finite bounds. `fit` of a PEtab problem of a
 * page (`petab.mjs`) takes every one of them by its name in camel case (`"nelderMead"`,
 * `{ cmaEs: { seed: 7 } }`).
 */
export const FIT_METHODS = Object.freeze({
  trust_region: Object.freeze({
    kind: "least_squares",
    settings: Object.freeze(["max_iterations", "max_seconds", "gradient_tolerance", "step_tolerance", "cost_tolerance", "max_evaluations", "loss", "f_scale", "x_scale", "diff_step", "automatic_diff_step", "hessian", "subproblem"]),
    options: Object.freeze([]),
    uses_start: true,
    finite_bounds: false,
  }),
  levenberg_marquardt: Object.freeze({
    kind: "least_squares",
    settings: Object.freeze(["max_iterations", "max_seconds", "gradient_tolerance", "step_tolerance", "cost_tolerance"]),
    options: Object.freeze(["tau", "rstep", "theta"]),
    uses_start: true,
    finite_bounds: false,
  }),
  differential_evolution: Object.freeze({
    kind: "global",
    settings: Object.freeze(["max_iterations", "max_seconds", "gradient_tolerance", "step_tolerance", "cost_tolerance", "max_evaluations", "x_scale", "diff_step", "automatic_diff_step", "hessian", "subproblem"]),
    options: Object.freeze(["seed", "population", "f", "dither", "cr", "tol", "atol", "polish"]),
    uses_start: false,
    finite_bounds: true,
  }),
  lbfgsb: Object.freeze({
    kind: "gradient",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations", "gradient_tolerance", "cost_tolerance"]),
    options: Object.freeze(["memory"]),
    uses_start: true,
    finite_bounds: false,
  }),
  tnc: Object.freeze({
    kind: "gradient",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations", "gradient_tolerance"]),
    options: Object.freeze(["memory", "max_cg_iterations", "cg_tolerance", "difference_step"]),
    uses_start: true,
    finite_bounds: false,
  }),
  slsqp: Object.freeze({
    kind: "gradient",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations"]),
    options: Object.freeze(["accuracy", "max_subproblem_iterations"]),
    uses_start: true,
    finite_bounds: false,
  }),
  bobyqa: Object.freeze({
    kind: "derivative_free",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations"]),
    options: Object.freeze(["initial_radius", "final_radius", "interpolation_points"]),
    uses_start: true,
    finite_bounds: false,
  }),
  cobyla: Object.freeze({
    kind: "derivative_free",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations"]),
    options: Object.freeze(["initial_radius", "final_radius"]),
    uses_start: true,
    finite_bounds: false,
  }),
  nelder_mead: Object.freeze({
    kind: "derivative_free",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations"]),
    options: Object.freeze(["adaptive", "simplex_size_tolerance", "simplex_cost_tolerance"]),
    uses_start: true,
    finite_bounds: false,
  }),
  mads: Object.freeze({
    kind: "derivative_free",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations"]),
    options: Object.freeze(["initial_poll_size", "minimum_poll_size"]),
    uses_start: true,
    finite_bounds: false,
  }),
  cma_es: Object.freeze({
    kind: "global",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations"]),
    options: Object.freeze(["seed", "sigma", "population", "distribution_tolerance"]),
    uses_start: true,
    finite_bounds: false,
  }),
  particle_swarm: Object.freeze({
    kind: "global",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations"]),
    options: Object.freeze(["seed", "swarm_size", "inertia", "cognitive", "social"]),
    uses_start: false,
    finite_bounds: true,
  }),
  direct: Object.freeze({
    kind: "global",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations"]),
    options: Object.freeze(["epsilon", "radius_tolerance", "volume_tolerance"]),
    uses_start: false,
    finite_bounds: true,
  }),
  gbnm: Object.freeze({
    kind: "global",
    settings: Object.freeze(["max_iterations", "max_seconds", "max_evaluations"]),
    options: Object.freeze(["seed", "restart_candidates", "initial_simplex_fraction"]),
    uses_start: true,
    finite_bounds: true,
  }),
});

/**
 * The status of a run of a fit which failed with an error of its own, its `message` the error
 * (`sbmlsim_core.FIT_FAILED_RUN` of python, `sbmlsim_fit::FAILED_RUN`).
 */
export const FIT_FAILED_RUN = "Failed";

/**
 * A document which cannot be planned: `kind` is `document`, `model`, `gap` or `unsupported` (see
 * `sbmlsim_core.FitProblemError`), and `gaps` the `[code, message]` of every gap of a problem
 * the engine does not fit, empty for the other kinds; `TypeError` is the kind of an input of
 * the wrong type, and `fit` the one of a fit of `fit` which fails.
 */
export class FitProblemError extends Error {
  constructor(kind, message, gaps = []) {
    super(message);
    this.name = "FitProblemError";
    this.kind = kind;
    this.gaps = gaps;
  }
}

/** The error of a call which failed. */
function fail(json) {
  return new FitProblemError(json.kind, json.message, json.gaps ?? []);
}

/** The JSON text of the input of a call. */
const inputText = documentInput;

/** A call of a handle of `compiler.wasm` whose error is a `FitProblemError`. */
function callHandleOf(compiler, name, head, inputs) {
  return callHandle(compiler, name, head, inputs, fail);
}

/**
 * The requests `fit/1` of the cost and of the evaluation of a document.
 *
 * @param {object|string} document the document `fitproblem/1` or its JSON text
 * @param {Record<string, string|{sbml: string, description?: object}>} models the models by id
 * @param {{compiler: {exports: object}, fit?: object, seed?: bigint|number}} options the compiler of `compile.mjs`,
 *   and a fit of the document as sbmlsim runs it, whose optimizer and starts the request of the
 *   cost carries: `{seed, algorithm?, size?, sampling?, min_bound?, max_seconds?, arguments?}`,
 *   `algorithm` `"LEAST_SQUARE"` (the default) or `"DIFFERENTIAL_EVOLUTION"`, `size` the runs (5),
 *   `sampling` of the starts (`"LOGUNIFORM_LHS"`, ...) and `arguments` the ones of scipy by their
 *   names, with the defaults of sbmlsim; the loss function of the settings is carried by the
 *   request as `loss`, which the fit applies to the residuals of its curves; `seed` the seed of
 *   the draws of distrib of the models, every condition drawing from the child seed of its index
 * @returns {{cost: object, evaluation: object|null, evaluation_error: object|null, draws:
 *   Record<string, string[]>}} see the module; `draws` the ids of the draws of distrib of every
 *   model which draws by its id
 * @throws {FitProblemError} for a document which cannot be planned, or a fit it does not run
 */
export function build(document, models, { compiler, fit, seed } = {}) {
  const input = withSeed(inputText(document, models, { fit }), seedDigits(seed, "the seed of a fit problem"));
  return parseJson(callJson(compiler, "fitproblem_build", input, fail).text);
}

/**
 * The plan every group of a document simulates, before the values of the parameters.
 *
 * @param {object|string} document the document `fitproblem/1` or its JSON text
 * @param {Record<string, string|{sbml: string, description?: object}>} models the models by id
 * @param {{compiler: {exports: object}}} options the compiler of `compile.mjs`
 * @returns {{plan: object, end: number|null}[]} the plan of `plan/1` and the end of every group
 * @throws {FitProblemError} for a document which does not fit its models
 */
export function plans(document, models, { compiler } = {}) {
  return parseJson(callJson(compiler, "fitproblem_plans", inputText(document, models), fail).text);
}

/**
 * The compiled model of the fit of a model of a request of a document, the model the engine
 * loads for its conditions.
 *
 * @param {object|string} document the document `fitproblem/1` or its JSON text
 * @param {Record<string, string|{sbml: string, description?: object}>} models the models by id
 * @param {{compiler: {exports: object}, request?: "cost"|"evaluation", model?: string}} options
 *   the compiler of `compile.mjs`, the request (the cost by default) and the id of the model
 *   (the first of the document by default)
 * @returns {{wasm: Uint8Array, description: object}} `model.wasm` and `model.json`
 * @throws {FitProblemError} for a document which cannot be planned or a model which does not
 *   compile
 */
export function compileFitModel(document, models, { compiler, request = "cost", model } = {}) {
  const answer = callJson(
    compiler,
    "fitproblem_compile",
    inputText(document, models, { request, model }),
    fail,
  );
  return { wasm: answer.bytes, description: JSON.parse(answer.text) };
}

/**
 * The fit of a request `fit/1` driven ask/tell: the optimizer of the request in
 * `compiler.wasm`, the simulations and the observables of the host (sbmlsim's `Custom`, the
 * curves of the reduction `host`) in the page.
 *
 * `simulate(simulations)` simulates the requests of `simulation/1` a step of the optimizer
 * needs (`[{model, request}]`, `model` the index of the model in `models`) and resolves to one
 * result per simulation in their order: the table `{columns, nRows, values}` of
 * `instance.simulate`, or `{error, kind}` of a simulation which failed (`kind` `integration`
 * for a failed integration, a point the fit may not take). `observe(question)` answers the
 * observables of the host of the simulations told last, as `runScan` asks them: `{observables,
 * points: [{index, time, columns}], scalars}`, answered by `{values: {id: [value of every
 * point]}, errors: [{observable, index, message}]}`; a point of an error fails its curve. The
 * core runs no function of the host itself, and a request without curves of the host never
 * calls `observe`. The fit runs from every start of the request (from the start of its
 * parameters without), one after the other, with the optimizer and the loss of the request, and
 * gives the best run, the first of the lowest cost, with every run in `runs`; a request with the
 * `identifiability` of the engine is refused, whose walk the page does not run: the analyses of
 * the optimum of a document are the `identifiability` of `fit` of `fit.mjs`.
 *
 * @param {object} request the request `fit/1`, e.g. `build(...).cost.request`
 * @param {{compiler: {exports: object}, simulate: Function, observe?: Function,
 *   models?: string[], signal?: AbortSignal}} options the compiler of `compile.mjs`, the host,
 *   the ids of the models in the order of the indices of the simulations (`["model"]` for a fit
 *   of one model) and a signal which stops the fit at its next step
 * @returns {Promise<{x: number[], cost: number, residuals: number[], iterations: number,
 *   evaluations: number, jacobians: number, status: string, runs: object[]}>} the fit, `x` the
 *   values of the parameters, and every run of it in the order of its start, in the shape of a
 *   run of a native fit (`start`, `values`, `cost`, `status`, `polish_status`, `iterations`,
 *   `evaluations`, `jacobians`, `jacobian`, `seconds`); `status` is one name of the optimizer,
 *   of an evolution the one of its population, and `polish_status` the one of its polish; a run
 *   which failed with an error of its own (an exception of `simulate` or `observe`, a failure of
 *   the engine which is no failed integration) has the status `Failed`, its `message`, its start
 *   as its values and an infinite cost, as natively, and the other runs go on
 * @throws {FitProblemError} of the kind `fit` for a request the fit refuses or a host which
 *   answers what it was not asked
 */
export async function fitRequest(
  request,
  { compiler, simulate, observe, models = ["model"], signal } = {},
) {
  if (typeof simulate !== "function") throw new TypeError("a fit is given the function simulate");
  const input = new TextEncoder().encode(stringifyJson({ request, models }));
  const { json: opened } = callHandleOf(compiler, "fitproblem_fit_open", [], [input]);
  const handle = opened.fit;
  try {
    const done = await askTell(compiler, "fitproblem_fit", handle, {
      simulate,
      observe,
      stop: () => signal?.aborted === true,
      fail,
      runFails: true,
      noObserve: () =>
        new FitProblemError(
          "fit",
          "the fit has observables of the host (Custom) and was given no observe function to compute them",
        ),
    });
    return {
      ...done,
      x: done.x.map(answerNumber),
      cost: answerNumber(done.cost),
      residuals: done.residuals.map(answerNumber),
      runs: done.runs.map((run) => ({
        ...run,
        start: run.start.map(answerNumber),
        values: run.values.map(answerNumber),
        cost: answerNumber(run.cost),
      })),
    };
  } finally {
    compiler.exports.fitproblem_fit_close(handle);
  }
}
