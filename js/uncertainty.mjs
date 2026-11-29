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

import { withBuffers } from "./compile.mjs";
import { hostUnits } from "./sampling.mjs";

/** The exports of `compiler.wasm` the uncertainty needs, the feature `sampling` of `sbmlsim-wasm`. */
const EXPORTS = ["allocate", "deallocate", "memory", "sampling_call"];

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

/** Whether this host stores numbers little-endian, as WebAssembly does. */
const LITTLE_ENDIAN = new Uint8Array(new Float64Array([1]).buffer)[7] === 0x3f;

/** The doubles of the arguments of a call. */
class Doubles {
  constructor() {
    this.chunks = [];
    this.length = 0;
  }

  /** A vector of numbers as `{at, shape}`. */
  vector(values, what) {
    const isView = ArrayBuffer.isView(values) && !(values instanceof DataView);
    if (!isView && !Array.isArray(values)) throw new TypeError(`${what} is an array of numbers`);
    const flat = Float64Array.from(values, (x) => {
      if (typeof x !== "number") throw new TypeError(`${what} is an array of numbers`);
      return x;
    });
    const at = this.length;
    this.chunks.push(flat);
    this.length += flat.length;
    return { at, shape: [flat.length] };
  }

  /** The little-endian bytes of the doubles. */
  bytes() {
    const values = new Float64Array(this.length);
    let at = 0;
    for (const chunk of this.chunks) {
      values.set(chunk, at);
      at += chunk.length;
    }
    if (!LITTLE_ENDIAN) {
      const view = new DataView(values.buffer);
      for (let k = 0; k < values.length; k += 1) view.setFloat64(8 * k, values[k], true);
    }
    return new Uint8Array(values.buffer);
  }
}

/** The JSON of a value of a request: a double JSON cannot hold as its string, a `BigInt` its digits. */
function toJson(value) {
  if (typeof value === "bigint") return value.toString();
  if (typeof value === "number") {
    if (Number.isNaN(value)) return "nan";
    if (value === Infinity) return "inf";
    if (value === -Infinity) return "-inf";
    return value;
  }
  if (Array.isArray(value) || ArrayBuffer.isView(value)) return Array.from(value, toJson);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, toJson(item)]));
  }
  return value === undefined ? null : value;
}

/** Whether a value of an answer is a double of it, `{at, shape}`. */
function isDoubles(value) {
  return (
    value !== null &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    Object.keys(value).length === 2 &&
    typeof value.at === "number" &&
    Array.isArray(value.shape)
  );
}

/** The doubles of an answer as numbers (`Float64Array` of a vector), a seed of digits a `BigInt`. */
function decode(value, values, key = "") {
  if (Array.isArray(value)) return value.map((item) => decode(item, values));
  if (isDoubles(value)) {
    if (value.shape.length === 0) return values[value.at];
    return values.slice(value.at, value.at + value.shape.reduce((a, b) => a * b, 1));
  }
  if (key === "seed" && typeof value === "string" && /^[0-9]+$/.test(value)) return BigInt(value);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([k, item]) => [k, decode(item, values, k)]));
  }
  return value;
}

/** The doubles of the little-endian bytes of an answer. */
function toDoubles(bytes) {
  if (LITTLE_ENDIAN) return new Float64Array(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
  return Float64Array.from({ length: bytes.length / 8 }, (_, k) => view.getFloat64(8 * k, true));
}

/** A seed of 53 bits of `crypto.getRandomValues`, which a double holds exactly. */
function drawSeed() {
  const [high, low] = globalThis.crypto.getRandomValues(new Uint32Array(2));
  return (high & 0x1fffff) * 2 ** 32 + low;
}

/** The calls of one instance of `compiler.wasm`. */
class Interface {
  constructor(compiler) {
    const exports = compiler?.exports;
    const missing = EXPORTS.filter((name) => exports?.[name] === undefined);
    if (missing.length > 0) {
      throw new Error(`compiler.wasm does not export ${missing.join(", ")}: it is built without the feature sampling`);
    }
    this.exports = exports;
  }

  /** Runs `sampling_call` of a request: the decoded answer, or the error thrown. */
  call(json, doubles = new Doubles()) {
    const encoded = new TextEncoder().encode(JSON.stringify(json));
    const bytes = doubles.bytes();
    const { status, answer, values } = withBuffers(this.exports, "compiler.wasm", (buffers) => {
      const input = buffers.put(encoded);
      const given = buffers.put(bytes);
      const out = buffers.allocate(16);
      const status = this.exports.sampling_call(...input, ...given, out);
      const [answer, values] = buffers.results(out, 2);
      return { status, answer, values };
    });
    const parsed = JSON.parse(new TextDecoder().decode(answer));
    if (status !== 1) {
      if (parsed.kind === "TypeError") throw new TypeError(parsed.message);
      throw new UncertaintyError(parsed.kind, parsed.message);
    }
    return decode(parsed, toDoubles(values));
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
  const api = new Interface(compiler);

  // a propagation the page lets go without `close()` is closed in the module when it is collected
  const closing = new FinalizationRegistry((handle) => {
    try {
      api.call({ function: "propagation_close", handle });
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
      this.#handle = api.call({ function: "propagation_open", request: toJson(drawn) }).handle;
      closing.register(this, this.#handle, this);
    }

    /** A call of the open propagation. */
    #call(name, fields = {}, doubles = new Doubles()) {
      if (this.#handle === null) throw new Error("The propagation is closed.");
      return api.call({ function: `propagation_${name}`, handle: this.#handle, ...fields }, doubles);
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
      const doubles = new Doubles();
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
      const doubles = new Doubles();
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
      api.call({ function: "propagation_close", handle: this.#handle });
      this.#handle = null;
    }
  }

  const uncertainMoments = (distribution, unit = null, options = {}) => {
    const { warn = (message) => console.warn(message) } = options;
    if (distribution === null || typeof distribution !== "object") {
      throw new TypeError("uncertainMoments(): the distribution is an object of its to_dict");
    }
    if (unit !== null && typeof unit !== "string") throw new TypeError("uncertainMoments(): the unit is a string");
    const { moments, warnings } = api.call({
      function: "uncertain_moments",
      distribution: toJson(distribution),
      unit,
      ...hostUnits("uncertainMoments", options),
    });
    if (typeof warn === "function") for (const warning of warnings) warn(warning);
    return moments;
  };
  Object.defineProperty(uncertainMoments, "name", { value: "uncertainMoments" });

  const constants = api.call({ function: "uncertainty_constants" });
  return Object.freeze({
    Propagation,
    uncertainMoments,
    ...constants,
    DESIGNS: Object.freeze(constants.DESIGNS),
    QUANTILES: Object.freeze(Array.from(constants.QUANTILES)),
  });
}
