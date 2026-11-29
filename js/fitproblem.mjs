// The requests `fit/1` of a fit of sbmlsim planned in `compiler.wasm` (since 0.47.0), the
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
// throws `FitProblemError` of the kind `gap` with the gaps of sbmlsim. `fit` runs the fit of a
// request ask/tell, the optimizer in `compiler.wasm` and the simulations and the observables of
// the host (sbmlsim's `Custom`) in the page.
//
// Plain ECMAScript without dependencies and without APIs of Node.

import { callJson, encodeObserved, encodeResults, questionOf } from "./calls.mjs";
import { withBuffers } from "./compile.mjs";

/** The contract of the document of a fit of sbmlsim. */
export const FITPROBLEM_CONTRACT = "fitproblem/1";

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
function inputText(document, models, extra = {}) {
  const documentText = typeof document === "string" ? document : JSON.stringify(document);
  if (models === null || typeof models !== "object") {
    throw new TypeError("the models of a document are an object of their SBML by their ids");
  }
  const entries = Object.entries(models).map(([id, model]) => {
    const value =
      typeof model === "string"
        ? { sbml: model }
        : { sbml: model?.sbml, ...(model?.description ? { description: model.description } : {}) };
    if (typeof value.sbml !== "string") {
      throw new TypeError(`the model '${id}' is its SBML or {sbml, description}`);
    }
    return `${JSON.stringify(id)}:${JSON.stringify(value)}`;
  });
  const rest = Object.entries(extra)
    .filter(([, value]) => value !== undefined)
    .map(([key, value]) => `,${JSON.stringify(key)}:${JSON.stringify(value)}`)
    .join("");
  return `{"document":${documentText},"models":{${entries.join(",")}}${rest}}`;
}

/**
 * The requests `fit/1` of the cost and of the evaluation of a document.
 *
 * @param {object|string} document the document `fitproblem/1` or its JSON text
 * @param {Record<string, string|{sbml: string, description?: object}>} models the models by id
 * @param {{compiler: {exports: object}, fit?: object}} options the compiler of `compile.mjs`,
 *   and a fit of the document as sbmlsim runs it, whose optimizer and starts the request of the
 *   cost carries: `{seed, algorithm?, size?, sampling?, min_bound?, max_seconds?, arguments?}`,
 *   `algorithm` `"LEAST_SQUARE"` (the default) or `"DIFFERENTIAL_EVOLUTION"`, `size` the runs (5),
 *   `sampling` of the starts (`"LOGUNIFORM_LHS"`, ...) and `arguments` the ones of scipy by their
 *   names, with the defaults of sbmlsim; the loss function of the settings is carried by the
 *   request as `loss`, which the fit applies to the residuals of its curves
 * @returns {{cost: object, evaluation: object|null, evaluation_error: object|null}} see the module
 * @throws {FitProblemError} for a document which cannot be planned, or a fit it does not run
 */
export function build(document, models, { compiler, fit } = {}) {
  const input = inputText(document, models, { fit });
  return JSON.parse(callJson(compiler, "fitproblem_build", input, fail).text);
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
  return JSON.parse(callJson(compiler, "fitproblem_plans", inputText(document, models), fail).text);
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

/** A call of a fit of `compiler.wasm` with the words `head` and the buffers `inputs`. */
function fitCall(compiler, name, head, inputs) {
  const exports = compiler?.exports;
  if (typeof exports?.[name] !== "function") {
    throw new Error(`compiler.wasm does not export ${name}`);
  }
  return withBuffers(exports, "compiler.wasm", (buffers) => {
    const pointers = inputs.map((bytes) => buffers.put(bytes));
    const out = buffers.allocate(16);
    const status = exports[name](...head, ...pointers.flat(), out);
    const [first, second] = buffers.results(out, 2);
    const text = new TextDecoder().decode(first);
    if (status !== 1) throw fail(JSON.parse(text));
    return { json: text === "" ? null : JSON.parse(text), bytes: second };
  });
}

/** A number of an answer of a fit: a number, or `"NaN"`, `"inf"` and `"-inf"`. */
function fitNumber(value) {
  if (value === "NaN") return NaN;
  if (value === "inf") return Infinity;
  if (value === "-inf") return -Infinity;
  return value;
}

/**
 * The fit of a request `fit/1` driven ask/tell (since 0.47.0): the optimizer of the request in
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
 * gives the best run, the first of the lowest cost, with every run in `runs`; a request with an
 * `identifiability` is refused, which the fit of a page does not compute.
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
 *   of an evolution the one of its population, and `polish_status` the one of its polish
 * @throws {FitProblemError} of the kind `fit` for a request the fit refuses or a host which
 *   answers what it was not asked
 */
export async function fit(request, { compiler, simulate, observe, models = ["model"], signal } = {}) {
  if (typeof simulate !== "function") throw new TypeError("a fit is given the function simulate");
  const input = new TextEncoder().encode(JSON.stringify({ request, models }));
  const { json: opened } = fitCall(compiler, "fitproblem_fit_open", [], [input]);
  const handle = opened.fit;
  try {
    for (;;) {
      if (signal?.aborted) compiler.exports.fitproblem_fit_stop(handle);
      const { json: answer, bytes } = fitCall(compiler, "fitproblem_fit_ask", [handle], []);
      if (answer.done !== undefined) {
        const done = answer.done;
        return {
          ...done,
          x: done.x.map(fitNumber),
          cost: fitNumber(done.cost),
          residuals: done.residuals.map(fitNumber),
          runs: done.runs.map((run) => ({
            ...run,
            start: run.start.map(fitNumber),
            values: run.values.map(fitNumber),
            cost: fitNumber(run.cost),
          })),
        };
      }
      if (answer.observe !== undefined) {
        if (typeof observe !== "function") {
          throw new FitProblemError(
            "fit",
            "the fit has observables of the host (Custom) and was given no observe function to compute them",
          );
        }
        const observed = encodeObserved(await observe(questionOf(answer.observe, bytes)));
        fitCall(compiler, "fitproblem_fit_observed", [handle], [observed.input, observed.bytes]);
        continue;
      }
      const results = await simulate(answer.simulate);
      const encoded = encodeResults(results);
      const told = new TextEncoder().encode(JSON.stringify({ results: encoded.results }));
      fitCall(compiler, "fitproblem_fit_tell", [handle], [told, encoded.bytes]);
    }
  } finally {
    compiler.exports.fitproblem_fit_close(handle);
  }
}
