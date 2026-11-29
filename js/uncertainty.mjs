// The propagation of uncertainty and the moments of an uncertain value in a JavaScript host (since
// 0.46.0): every name of `sbmlsim_core.uncertainty` of python, the Rust of the crate
// `sbmlsim-sampling` (`propagation`, `uncertain`) in `compiler.wasm`.
//
// Plain ECMAScript without dependencies and without APIs of Node, so it runs in browsers as well:
//
//   import { createCompiler } from "sbmlsim-core/compile";
//   import { createUncertainty } from "sbmlsim-core/uncertainty";
//   const uncertainty = createUncertainty({ compiler: await createCompiler({ compiler: compilerWasm }) });
//   const propagation = new uncertainty.Propagation({
//     scenarios: ["default"],
//     variables: [{ key: "ke", distribution: { type: "Uniform", lower: 0.1, upper: 0.3, relative: null } }],
//     outputs: ["cmax"], n_start: 64,
//   });
//   for (let ask = propagation.ask(); ask.kind !== "done"; ask = propagation.ask()) {
//     if (ask.kind === "draws") simulate(ask.scenario, ask.start, ask.stop, ask.values.ke.values);
//     else for (const [start, stop] of ask.blocks) propagation.tell(start, stop, { default: { cmax: outputsOf(start, stop) } });
//   }
//   propagation.summary(); // a row per scenario and output with the Monte Carlo errors
//   const [mean, sd] = uncertainty.uncertainMoments({ type: "Truncated", distribution: normal, lower: 0, upper: null });
//
// - `Propagation` is the class of python: the request `propagation/1` (the fields of python,
//   `n_start`, `block_size`, `short_units`, `unit_definitions` (the units the host defines), ...
//   as python names them), `ask()` (`{kind: "draws",
//   scenario, start, stop, values}` with the values of every variable as `{values: Float64Array,
//   unit}`, `{kind: "pending", blocks}` or `{kind: "done"}`), `tell(start, stop, outputs)` (scenario
//   to output to an array of its value per draw, a failed draw NaN), `summary({outputs, quantiles,
//   level})`, `report()`, `record()`, `rounds()`, `close()` and `warnings`, `n`, `outputs`. The
//   propagation lives in the module of `compiler.wasm` between the calls of the page (a handle of
//   `propagation_open`), so a tell carries the outputs of its block only and a propagation of
//   many blocks costs the page what it costs natively; `close()` drops it (a propagation which is
//   collected without it is closed then). A request without a seed gets one drawn of 53 bits by
//   `crypto.getRandomValues`; a seed past `Number.MAX_SAFE_INTEGER` is a `BigInt`, and so is the one
//   of the record.
// - `uncertainMoments(distribution, unit, {warn, units})` is `uncertain_moments` of python, `[mean, sd]`
//   (`units` the units the host defines, name to expression);
//   an integral which does not reach the tolerance of `quad` is reported to `warn` (a function of
//   the message, `console.warn` by default, `null` for none), as python logs it.
// - A value python refuses throws an `UncertaintyError` with the message of python and `kind`, the
//   class of its exception; a value of a type python refuses a `TypeError`.

import { Request, createCall, drawSeed, toJson } from "./calls.mjs";
import { hostUnits } from "./sampling.mjs";

/** A value the uncertainty refuses, with the message of python and the class of its exception. */
export class UncertaintyError extends Error {
  /**
   * @param {string} kind the class of the exception of python, `ValueError` mostly
   * @param {string} message the message of python
   */
  constructor(kind, message) {
    super(message);
    this.name = "UncertaintyError";
    /** The class of the exception python raises for the value. */
    this.kind = kind;
  }
}

/**
 * The uncertainty of a compiler: the class `Propagation`, the function `uncertainMoments` and the
 * constants of `sbmlsim_core.uncertainty` of python.
 *
 * @param {{compiler: {exports: WebAssembly.Exports}}} options the compiler of `createCompiler`
 *   (`compile.mjs`) of a `compiler.wasm` built with the feature `sampling`, the default
 * @returns {object} the class, the function and the constants, synchronous
 */
export function createUncertainty({ compiler } = {}) {
  if (!compiler) throw new TypeError("createUncertainty needs the compiler of createCompiler");
  const run = createCall({
    compiler,
    call: "sampling_call",
    feature: "sampling",
    ErrorClass: UncertaintyError,
    key: (key) => key,
    // a seed past the integers a double holds is the string of its digits
    item: (key, value) => (key === "seed" && typeof value === "string" && /^[0-9]+$/.test(value) ? BigInt(value) : value),
  });
  /** A call of the module, its doubles those of `request`. */
  const call = (json, request = new Request(json.function)) => run(request, json);

  // a propagation the page lets go without `close()` is closed in the module when it is collected
  const closing = new FinalizationRegistry((handle) => {
    try {
      call({ function: "propagation_close", handle });
    } catch {
      // the module of a page which is gone
    }
  });

  /** A propagation of a request `propagation/1`, see the module. */
  class Propagation {
    #handle;

    constructor(request) {
      if (request === null || typeof request !== "object" || Array.isArray(request)) {
        throw new TypeError("Propagation(): the request is an object");
      }
      const drawn = { ...request };
      if (drawn.seed === undefined || drawn.seed === null) drawn.seed = drawSeed();
      // the request checked as python checks it, the propagation kept in the module
      this.#handle = call({ function: "propagation_open", request: toJson(drawn) }).handle;
      closing.register(this, this.#handle, this);
    }

    /** A call of the open propagation. */
    #call(name, fields = {}, doubles = new Request(`propagation_${name}`)) {
      if (this.#handle === null) throw new Error("The propagation is closed.");
      return call({ function: `propagation_${name}`, handle: this.#handle, ...fields }, doubles);
    }

    /** The next ask: the draws of a block of a scenario, the pending blocks or done. */
    ask() {
      const answer = this.#call("ask");
      return answer.kind === "draws" ? { ...answer, values: Object.fromEntries(answer.values) } : answer;
    }

    /** Tells the outputs of the draws `start..stop` in every scenario; only they cross. */
    tell(start, stop, outputs) {
      if (!Number.isInteger(start) || !Number.isInteger(stop) || start < 0 || stop < 0) {
        throw new TypeError("tell(): start and stop are draws, integers which are not negative");
      }
      if (outputs === null || typeof outputs !== "object") {
        throw new TypeError("tell(): the outputs are an object of the scenarios");
      }
      const doubles = new Request("tell");
      const encoded = Object.fromEntries(
        Object.entries(outputs).map(([scenario, byOutput]) => {
          if (byOutput === null || typeof byOutput !== "object") {
            throw new TypeError(`tell(): the outputs of the scenario '${scenario}' are an object of the outputs`);
          }
          return [
            scenario,
            Object.fromEntries(
              Object.entries(byOutput).map(([output, values]) => [
                output,
                doubles.vector(values, `tell(): the values of the output '${output}' of the scenario '${scenario}'`),
              ]),
            ),
          ];
        }),
      );
      this.#call("tell", { start, stop, outputs: encoded }, doubles);
    }

    /** The summaries of the outputs with their Monte Carlo errors, a row each. */
    summary({ outputs, quantiles, level } = {}) {
      const doubles = new Request("summary");
      const fields = {};
      if (outputs !== undefined && outputs !== null) fields.names = Array.from(outputs, String);
      if (quantiles !== undefined && quantiles !== null) fields.quantiles = doubles.vector(quantiles, "summary(): the quantiles");
      if (level !== undefined && level !== null) fields.level = doubles.vector([level], "summary(): the level");
      return this.#call("summary", fields, doubles);
    }

    /** The report of the hypotheses, a row each. */
    report() {
      return this.#call("report");
    }

    /** The record of the propagation. */
    record() {
      return this.#call("state").record;
    }

    /** The rounds of the adaptive number of draws. */
    rounds() {
      return this.#call("state").rounds;
    }

    /** The warnings, which python logs. */
    get warnings() {
      return this.#call("state").warnings;
    }

    /** The number of draws. */
    get n() {
      return this.#call("state").n;
    }

    /** The outputs told, in the order of the first tell. */
    get outputs() {
      return this.#call("state").outputs;
    }

    /** Drops the propagation from the module; a later call throws. */
    close() {
      if (this.#handle === null) return;
      closing.unregister(this);
      call({ function: "propagation_close", handle: this.#handle });
      this.#handle = null;
    }
  }

  const uncertainMoments = (distribution, unit = null, options = {}) => {
    const { warn = (message) => console.warn(message) } = options;
    if (distribution === null || typeof distribution !== "object") {
      throw new TypeError("uncertainMoments(): the distribution is an object of its to_dict");
    }
    if (unit !== null && typeof unit !== "string") throw new TypeError("uncertainMoments(): the unit is a string");
    const { moments, warnings } = call({
      function: "uncertain_moments",
      distribution: toJson(distribution),
      unit,
      ...hostUnits("uncertainMoments", options),
    });
    if (typeof warn === "function") for (const warning of warnings) warn(warning);
    return moments;
  };
  Object.defineProperty(uncertainMoments, "name", { value: "uncertainMoments" });

  const constants = call({ function: "uncertainty_constants" });
  return Object.freeze({
    Propagation,
    uncertainMoments,
    ...constants,
    DESIGNS: Object.freeze(constants.DESIGNS),
    QUANTILES: Object.freeze(Array.from(constants.QUANTILES)),
  });
}
