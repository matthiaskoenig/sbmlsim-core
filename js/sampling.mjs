// The sampling of sbmlsim in a JavaScript host (since 0.46.0): every function of
// `sbmlsim_core.sampling` of python, the Rust of the crate `sbmlsim-sampling` in `compiler.wasm`:
// the designs of a scan (`design/1`), the distributions of the designs, the grammar of the
// distrib formulas and the domains of the quantities of a model.
//
// Plain ECMAScript without dependencies and without APIs of Node, so it runs in browsers as well:
//
//   import { createCompiler } from "sbmlsim-core/compile";
//   import { createSampling } from "sbmlsim-core/sampling";
//   const sampling = createSampling({ compiler: await createCompiler({ compiler: compilerWasm }) });
//   const normal = { type: "Normal", mean: null, sd: null, cv: 0.2 };
//   const [values, unit] = sampling.ppf(normal, [0.05, 0.5, 0.95], { value: 2, unit: "mg" });
//   const truncated = sampling.distributionFromFormula("lognormal(-1.2, 0.3, 0.1, 1)");
//   const domains = sampling.domains(sbmlText); // { k: { lower: 0, upper: Infinity, values: "continuous" }, ... }
//   sampling.clip(domains.k, -1); // 0
//   const { values, record } = sampling.design({
//     method: "lhs", distributions: { k: normal }, options: { n: 16 }, seed: 1, references: { k: 2 },
//   }); // values.k.values: a Float64Array of 16 points
//   const { raw, normalized } = sampling.localIndex(record, labels, values); // a local design
//
// The functions are those of python with their names in camelCase (`parse_distrib` is
// `parseDistrib`), their values and their errors: the module only converts the arguments and the
// results, the function and its checks are the Rust python calls (`sampling_call` of
// `crates/wasm/src/sampling.rs`).
//
// - A distribution is the object of its `to_dict` of sbmlsim (`{type: "Uniform", lower: 0, upper:
//   1, relative: null}`), a number of it a number or a quantity `{value, unit}`; a reference of a
//   relative distribution is a number or a quantity. A domain is `{lower, upper, values}` with the
//   value set `"continuous"` (the default), `"integer"` or `"boolean"`.
// - An array of probabilities or values is any array of numbers (a typed array included), nested
//   arrays the dimensions of numpy, a number alone an array of no dimension; the values come back
//   in its shape, a vector as a `Float64Array`, a matrix as an array of `Float64Array` rows. A
//   tuple of python is an array.
// - A value python refuses throws a `SamplingError` with the message of python and `kind`, the
//   class of the exception of python (`ValueError` or `OverflowError`); where python raises a
//   `TypeError` (a field a distribution does not have) a `TypeError` with its message is thrown,
//   as for an argument the module cannot convert.
// - The units a host defines (sbmlsim's `define_unit`, a unit of a model whose factor is no
//   prefix) are the option `units` of `ppf`, `cdf`, `unit`, `isRelative`, `normalize` and
//   `distributionText` (`ppf(d, u, ref, {units: {IU_x: "0.6 * microgram"}})`) and the field
//   `units` of a request of `design`: an object of names to expressions in the order of their
//   definitions, which every quantity of the call converts with.
// - An interval which `clip` widens onto the integers of a domain is reported to the option
//   `warn` (a function of the message, `console.warn` by default, `null` for none), as python logs
//   it as a warning.
//
// - A design (`design`) is the request `design/1` of python with the same fields; its values and
//   coordinates come back by target as `{values: Float64Array, unit}`, in the order of the
//   targets, with the labels, the record and the warnings (which python logs). A seed is an
//   integer number or, past `Number.MAX_SAFE_INTEGER`, a `BigInt`, and a seed of the record
//   past it a `BigInt`; a design which draws and has no seed gets one drawn of 53 bits by
//   `crypto.getRandomValues`. The references of a design come from `references` of
//   `sbmlsim-core/scan`, computed by the engine core.
// - The local index of a local design (`localIndex(record, labels, values, {dim})`) takes the
//   values of its points with the axis of the labels first and gives `{parameters, raw,
//   normalized, failed}`, the indices of a row per target.
//
// The probabilities, values and bounds cross the boundary as their bits; a number of a
// distribution or of a reference crosses as JSON (`Infinity` and `NaN` as their strings), where
// `-0` is `0`. Where python writes a number of a distribution into a message as it was given
// (`1` of the int 1), JavaScript cannot tell 1 from 1.0 and the message has the double (`1.0`).

import { withBuffers } from "./compile.mjs";

/** The exports of `compiler.wasm` the sampling needs, the feature `sampling` of `sbmlsim-wasm`. */
const SAMPLING_EXPORTS = ["allocate", "deallocate", "memory", "sampling_call"];

/** A value the sampling refuses, with the message of python and the class of its exception. */
export class SamplingError extends Error {
  /**
   * @param {string} kind the class of the exception of python: `ValueError` or `OverflowError`
   * @param {string} message the message of python
   */
  constructor(kind, message) {
    super(message);
    this.name = "SamplingError";
    /** The class of the exception python raises for the value. */
    this.kind = kind;
  }
}

/** Whether this host stores numbers little-endian, as WebAssembly does. */
const LITTLE_ENDIAN = new Uint8Array(new Float64Array([1]).buffer)[7] === 0x3f;

/** The doubles of the arguments of a call and the JSON which refers to them. */
class Request {
  constructor(name) {
    this.name = name;
    this.chunks = [];
    this.length = 0;
  }

  /** Adds values of a shape: their `{at, shape}`. */
  push(values, shape) {
    const at = this.length;
    this.chunks.push(values);
    this.length += values.length;
    return { at, shape };
  }

  /** The values of any shape as `{at, shape}`, in the order numpy ravels them. */
  array(value, what) {
    const shape = [];
    const flat = [];
    const ragged = () => new TypeError(`${this.name}(): the nested arrays of ${what} are not of one shape`);
    const walk = (item, depth) => {
      if (typeof item === "number") {
        if (depth !== shape.length) throw ragged();
        flat.push(item);
        return;
      }
      const isView = ArrayBuffer.isView(item) && !(item instanceof DataView);
      if (!isView && !Array.isArray(item)) {
        throw new TypeError(`${this.name}(): ${what} is neither a number nor an array of numbers`);
      }
      if (depth === shape.length) {
        if (flat.length > 0) throw ragged();
        shape.push(item.length);
      } else if (depth > shape.length || shape[depth] !== item.length) {
        throw ragged();
      }
      for (const element of item) walk(typeof element === "bigint" ? Number(element) : element, depth + 1);
    };
    walk(value, 0);
    return this.push(Float64Array.from(flat), shape);
  }

  /** A number alone. */
  number(value, what) {
    if (typeof value !== "number") throw new TypeError(`${this.name}(): ${what} is a number`);
    return this.push(Float64Array.of(value), []);
  }

  /** A domain, its bounds as doubles. */
  domain(value, what = "the domain") {
    if (value === null || typeof value !== "object") {
      throw new TypeError(`${this.name}(): ${what} is an object {lower, upper, values}`);
    }
    return {
      lower: this.number(value.lower, `the lower bound of ${what}`),
      upper: this.number(value.upper, `the upper bound of ${what}`),
      values: value.values ?? null,
    };
  }

  /** The bytes of the values, the little-endian bytes of their doubles. */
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

/** The JSON of a distribution or a reference: a double JSON cannot hold as its string. */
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

/** The strings of the doubles JSON cannot hold, a number of a distribution. */
const NON_FINITE = { inf: Infinity, "-inf": -Infinity, nan: NaN };

/** A distribution of its JSON, its strings of doubles as numbers (`type` and `unit` are names). */
function fromJson(value, key = "") {
  if (typeof value === "string") {
    return key !== "type" && key !== "unit" && Object.hasOwn(NON_FINITE, value) ? NON_FINITE[value] : value;
  }
  if (Array.isArray(value)) return value.map((item) => fromJson(item));
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([k, item]) => [k, fromJson(item, k)]));
  }
  return value;
}

/** The record of a design of its JSON: a seed past the integers a double holds is a `BigInt`. */
function recordOf(json) {
  const record = fromJson(json);
  const seed = record?.options?.seed;
  if (typeof seed === "string" && /^[0-9]+$/.test(seed)) record.options.seed = BigInt(seed);
  return record;
}

/** The methods of a design which draw no points and take no seed. */
const SEEDLESS = new Set(["local", "fit_repeats"]);

/** A seed of 53 bits of `crypto.getRandomValues`, which a double holds exactly. */
function drawSeed() {
  const [high, low] = globalThis.crypto.getRandomValues(new Uint32Array(2));
  return (high & 0x1fffff) * 2 ** 32 + low;
}

/** Whether a value of an answer is an array of its doubles, `{at, shape}`. */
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

/** An array of the doubles of an answer: a number, a `Float64Array` or nested rows. */
function shaped(values, at, shape) {
  if (shape.length === 0) return values[at];
  if (shape.length === 1) return values.slice(at, at + shape[0]);
  const [rows, ...rest] = shape;
  const size = rest.reduce((product, n) => product * n, 1);
  return Array.from({ length: rows }, (_, i) => shaped(values, at + i * size, rest));
}

/** The arrays of doubles of an answer as numbers and arrays. */
function decode(value, values) {
  if (Array.isArray(value)) return value.map((item) => decode(item, values));
  if (isDoubles(value)) return shaped(values, value.at, value.shape);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, decode(item, values)]));
  }
  return value;
}

/** The doubles of the little-endian bytes of an answer. */
function toDoubles(bytes) {
  if (LITTLE_ENDIAN) return new Float64Array(bytes.buffer, bytes.byteOffset, bytes.length / 8);
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
  return Float64Array.from({ length: bytes.length / 8 }, (_, k) => view.getFloat64(8 * k, true));
}

/** A text argument. */
function text(name, value, what) {
  if (typeof value !== "string") throw new TypeError(`${name}(): ${what} is a string`);
  return value;
}

/** The calls of the sampling of one instance of `compiler.wasm`. */
class Interface {
  constructor(compiler) {
    const exports = compiler?.exports;
    const missing = SAMPLING_EXPORTS.filter((name) => exports?.[name] === undefined);
    if (missing.length > 0) {
      throw new Error(
        `compiler.wasm does not export ${missing.join(", ")}: it is built without the feature sampling`,
      );
    }
    this.exports = exports;
  }

  /** Runs `sampling_call` of a request: the decoded answer, or the error thrown. */
  call(request, json) {
    const encoded = new TextEncoder().encode(JSON.stringify(json));
    const bytes = request.bytes();
    // every buffer of the call is freed whatever happens, the words read little-endian
    const { status, answer, doubles } = withBuffers(this.exports, "compiler.wasm", (buffers) => {
      const input = buffers.put(encoded);
      const values = buffers.put(bytes);
      const out = buffers.allocate(16);
      const status = this.exports.sampling_call(...input, ...values, out);
      const [answer, doubles] = buffers.results(out, 2);
      return { status, answer, doubles };
    });
    const parsed = JSON.parse(new TextDecoder().decode(answer));
    if (status !== 1) {
      if (parsed.kind === "TypeError") throw new TypeError(parsed.message);
      throw new SamplingError(parsed.kind, parsed.message);
    }
    return decode(parsed, toDoubles(doubles));
  }
}

/**
 * The sampling of a compiler: every function of `sbmlsim_core.sampling` of python by its name in
 * camelCase and its constants by their names (`EPS`, `MAX_SIGMA`, `TYPES`, ...).
 *
 * @param {{compiler: {exports: WebAssembly.Exports}}} options the compiler of `createCompiler`
 *   (`compile.mjs`) of a `compiler.wasm` built with the feature `sampling`, the default
 * @returns {object} the functions and the constants, synchronous
 */
/**
 * The field `units` of a call of the units a host defines, of its option `units`.
 *
 * @param {string} name the function, for a message
 * @param {{units?: Object<string, string>}|undefined} options the options of the call
 * @returns {{units?: Object<string, string>}} the field, none without units
 */
export function hostUnits(name, options) {
  const units = options?.units;
  if (units === undefined || units === null) return {};
  if (typeof units !== "object" || Array.isArray(units) || units instanceof Map) {
    throw new TypeError(`${name}(): the units are an object of names to expressions`);
  }
  for (const [unit, expression] of Object.entries(units)) {
    if (typeof expression !== "string") {
      throw new TypeError(`${name}(): the expression of the unit '${unit}' is a string`);
    }
  }
  return { units };
}

export function createSampling({ compiler } = {}) {
  if (!compiler) throw new TypeError("createSampling needs the compiler of createCompiler");
  const api = new Interface(compiler);
  /** A call of a function of python of the arguments a function of a request builds. */
  const run = (name, build) => {
    const request = new Request(name);
    return api.call(request, { function: name, ...build(request) });
  };
  const reference = (value) => (value === undefined || value === null ? null : toJson(value));
  const sampling = {
    ppf: (distribution, u, ref, options) =>
      run("ppf", (r) => ({
        distribution: toJson(distribution),
        u: r.array(u, "u"),
        reference: reference(ref),
        ...hostUnits("ppf", options),
      })),
    cdf: (distribution, x, ref, options) =>
      run("cdf", (r) => ({
        distribution: toJson(distribution),
        x: r.array(x, "x"),
        reference: reference(ref),
        ...hostUnits("cdf", options),
      })),
    unit: (distribution, ref, options) =>
      run("unit", () => ({ distribution: toJson(distribution), reference: reference(ref), ...hostUnits("unit", options) })),
    isRelative: (distribution, options) =>
      run("is_relative", () => ({ distribution: toJson(distribution), ...hostUnits("isRelative", options) })),
    normalize: (distribution, options) =>
      fromJson(run("normalize", () => ({ distribution: toJson(distribution), ...hostUnits("normalize", options) }))),
    distributionText: (distribution, options) =>
      run("distribution_text", () => ({ distribution: toJson(distribution), ...hostUnits("distributionText", options) })),
    parseDistrib: (formula) => run("parse_distrib", () => ({ formula: text("parseDistrib", formula, "formula") })),
    support: (formula) => run("support", () => ({ formula: text("support", formula, "formula") })),
    distributionFromFormula: (formula) =>
      fromJson(
        run("distribution_from_formula", () => ({
          formula: text("distributionFromFormula", formula, "formula"),
        })),
      ),
    domain: (lower, upper, values = "continuous") =>
      run("domain", (r) => ({
        lower: r.number(lower, "lower"),
        upper: r.number(upper, "upper"),
        values: text("domain", values, "values"),
      })),
    domains: (sbml) =>
      Object.fromEntries(run("domains", () => ({ sbml: text("domains", sbml, "the SBML") }))),
    clip: (domain, lower, upper, { warn = (message) => console.warn(message) } = {}) => {
      const answer = run("clip", (r) => ({
        domain: r.domain(domain),
        lower: r.number(lower, "lower"),
        upper: upper === undefined || upper === null ? null : r.number(upper, "upper"),
      }));
      if (typeof answer === "number") return answer;
      if (answer.warning !== null && typeof warn === "function") warn(answer.warning);
      return answer.interval;
    },
    contains: (domain, value) =>
      run("contains", (r) => ({ domain: r.domain(domain), value: r.number(value, "value") })),
    domainText: (domain) => run("domain_text", (r) => ({ domain: r.domain(domain) })),
    design: (request) => {
      if (request === null || typeof request !== "object") throw new TypeError("design(): the request is an object");
      const drawn = { ...request };
      if ((drawn.seed === undefined || drawn.seed === null) && !SEEDLESS.has(drawn.method)) drawn.seed = drawSeed();
      const answer = run("design", () => ({ request: toJson(drawn) }));
      return {
        values: Object.fromEntries(answer.values),
        labels: answer.labels,
        coordinates: Object.fromEntries(answer.coordinates),
        record: recordOf(answer.record),
        warnings: answer.warnings,
      };
    },
    unitCube: (record, d) => {
      if (!Number.isInteger(d) || d < 0) throw new TypeError("unitCube(): d is a number of targets");
      return run("unit_cube", () => ({ record: toJson(record), d }));
    },
    localIndex: (record, labels, values, { dim = "local" } = {}) => {
      if (!Array.isArray(labels)) throw new TypeError("localIndex(): the labels are an array of strings");
      return run("local_index", (r) => ({
        record: toJson(record),
        labels: labels.map(String),
        values: r.array(values, "values"),
        dim: text("localIndex", dim, "dim"),
      }));
    },
    profileDensity: (profile) => run("profile_density", () => ({ profile: toJson(profile) })),
    drawProfile: (x, density, u) =>
      run("draw_profile", (r) => ({ x: r.array(x, "x"), density: r.array(density, "density"), u: r.array(u, "u") })),
  };
  for (const [name, fn] of Object.entries(sampling)) Object.defineProperty(fn, "name", { value: name });
  const constants = run("constants", () => ({}));
  Object.assign(sampling, constants, {
    TYPES: Object.freeze(constants.TYPES),
    ARGUMENTS: Object.freeze(Object.fromEntries(Object.entries(constants.ARGUMENTS).map(([k, v]) => [k, Object.freeze(v)]))),
    VALUE_SET_URL: Object.freeze(constants.VALUE_SET_URL),
    METHODS: Object.freeze(constants.METHODS),
    CUBE_METHODS: Object.freeze(constants.CUBE_METHODS),
  });
  return Object.freeze(sampling);
}
