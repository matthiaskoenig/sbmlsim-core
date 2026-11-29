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
// throws `FitProblemError` of the kind `gap` with the gaps of sbmlsim.
//
// Plain ECMAScript without dependencies and without APIs of Node.

import { callJson } from "./calls.mjs";

/** The contract of the document of a fit of sbmlsim. */
export const FITPROBLEM_CONTRACT = "fitproblem/1";

/**
 * A document which cannot be planned: `kind` is `document`, `model`, `gap` or `unsupported` (see
 * `sbmlsim_core.FitProblemError`), and `gaps` the `[code, message]` of every gap of a problem
 * the engine does not fit, empty for the other kinds; `TypeError` is the kind of an input of
 * the wrong type.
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
 * @param {{compiler: {exports: object}, optimizer?: boolean}} options the compiler of
 *   `compile.mjs`, and whether the refusals which are matters of the optimizer (a loss function,
 *   a bound which is not finite) are lifted, for a host which evaluates the residuals of such a
 *   problem: the residuals of the request are the ones before the loss, which the request
 *   carries as `loss` and the fit of the engine refuses
 * @returns {{cost: object, evaluation: object|null, evaluation_error: object|null}} see the module
 * @throws {FitProblemError} for a document which cannot be planned
 */
export function build(document, models, { compiler, optimizer } = {}) {
  const input = inputText(document, models, { optimizer: optimizer ? true : undefined });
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
