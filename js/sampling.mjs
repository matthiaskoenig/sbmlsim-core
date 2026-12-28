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

import { Request, createCall, double, drawSeed, toJson } from "./calls.mjs";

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

/** A domain of a request, its bounds as doubles. */
function domainOf(request, value, what = "the domain") {
  if (value === null || typeof value !== "object") {
    throw new TypeError(`${request.name}(): ${what} is an object {lower, upper, values}`);
  }
  return {
    lower: request.number(value.lower, `the lower bound of ${what}`),
    upper: request.number(value.upper, `the upper bound of ${what}`),
    values: value.values ?? null,
  };
}

/** A number of a distribution or a reference of its JSON: a double or a quantity `{value, unit}`. */
function numberOf(value) {
  if (Array.isArray(value)) return value.map(numberOf);
  if (value !== null && typeof value === "object") {
    return Object.hasOwn(value, "value") ? { ...value, value: double(value.value) } : value;
  }
  return double(value);
}

/**
 * A distribution of its JSON: its `type` a name, a nested `distribution` (of `Truncated`) a
 * distribution and every other field a number of it (a double, a quantity, `values` of an
 * `Empirical`), the strings of the doubles JSON cannot hold read as the doubles.
 */
function distributionOf(json) {
  if (json === null || typeof json !== "object" || Array.isArray(json)) return json;
  return Object.fromEntries(
    Object.entries(json).map(([key, item]) => {
      if (key === "type") return [key, item];
      if (key === "distribution") return [key, distributionOf(item)];
      return [key, numberOf(item)];
    }),
  );
}

/** The values of an object by its keys through a function; another value as it is. */
function mapValues(value, fn) {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return value;
  return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, fn(item)]));
}

/**
 * The options of a record whose values are doubles: the step of a local design, its clamped
 * pairs, the level of a profile and the costs of the repeats of a fit. Every other option (a
 * target, a pid, a scale, an opid, a sid, the method of a population) is text, an SId `inf` as well.
 */
const DOUBLE_OPTIONS = {
  delta: numberOf,
  alpha: numberOf,
  costs: numberOf,
  clamped: (clamped) => mapValues(clamped, numberOf),
};

/**
 * The record of a design of its JSON: the doubles of its distributions, references and options
 * as numbers, a seed past the integers a double holds a `BigInt`.
 */
function recordOf(json) {
  if (json === null || typeof json !== "object" || Array.isArray(json)) return json;
  const record = { ...json };
  if (Object.hasOwn(record, "distributions")) record.distributions = mapValues(record.distributions, distributionOf);
  if (Object.hasOwn(record, "references")) record.references = mapValues(record.references, numberOf);
  const options = record.options;
  if (options !== null && typeof options === "object" && !Array.isArray(options)) {
    record.options = Object.fromEntries(
      Object.entries(options).map(([key, item]) => [key, Object.hasOwn(DOUBLE_OPTIONS, key) ? DOUBLE_OPTIONS[key](item) : item]),
    );
    const seed = record.options.seed;
    if (typeof seed === "string" && /^[0-9]+$/.test(seed)) record.options.seed = BigInt(seed);
  }
  return record;
}

/** The methods of a design which draw no points and take no seed. */
const SEEDLESS = new Set(["local", "fit_repeats", "sample_parameters"]);

/** A text argument. */
function text(name, value, what) {
  if (typeof value !== "string") throw new TypeError(`${name}(): ${what} is a string`);
  return value;
}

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

/**
 * The sampling of a compiler: every function of `sbmlsim_core.sampling` of python by its name in
 * camelCase and its constants by their names (`EPS`, `MAX_SIGMA`, `TYPES`, ...).
 *
 * @param {{compiler: {exports: WebAssembly.Exports}}} options the compiler of `createCompiler`
 *   (`compile.mjs`) of a `compiler.wasm` built with the feature `sampling`, the default
 * @returns {object} the functions and the constants, synchronous
 */
export function createSampling({ compiler } = {}) {
  if (!compiler) throw new TypeError("createSampling needs the compiler of createCompiler");
  const call = createCall({
    compiler,
    call: "sampling_call",
    feature: "sampling",
    ErrorClass: SamplingError,
    key: (key) => key,
  });
  /** A call of a function of python of the arguments a function of a request builds. */
  const run = (name, build) => {
    const request = new Request(name);
    return call(request, { function: name, ...build(request) });
  };
  const reference = (value) => (value === undefined || value === null ? null : toJson(value));
  const sampling = {
    ppf: (distribution, u, ref, options) =>
      run("ppf", (r) => ({
        distribution: toJson(distribution),
        u: r.doubles(u, "u"),
        reference: reference(ref),
        ...hostUnits("ppf", options),
      })),
    cdf: (distribution, x, ref, options) =>
      run("cdf", (r) => ({
        distribution: toJson(distribution),
        x: r.doubles(x, "x"),
        reference: reference(ref),
        ...hostUnits("cdf", options),
      })),
    unit: (distribution, ref, options) =>
      run("unit", () => ({ distribution: toJson(distribution), reference: reference(ref), ...hostUnits("unit", options) })),
    isRelative: (distribution, options) =>
      run("is_relative", () => ({ distribution: toJson(distribution), ...hostUnits("isRelative", options) })),
    normalize: (distribution, options) =>
      distributionOf(run("normalize", () => ({ distribution: toJson(distribution), ...hostUnits("normalize", options) }))),
    distributionText: (distribution, options) =>
      run("distribution_text", () => ({ distribution: toJson(distribution), ...hostUnits("distributionText", options) })),
    parseDistrib: (formula) => run("parse_distrib", () => ({ formula: text("parseDistrib", formula, "formula") })),
    support: (formula) => run("support", () => ({ formula: text("support", formula, "formula") })),
    distributionFromFormula: (formula) =>
      distributionOf(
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
        domain: domainOf(r, domain),
        lower: r.number(lower, "lower"),
        upper: upper === undefined || upper === null ? null : r.number(upper, "upper"),
      }));
      if (typeof answer === "number") return answer;
      if (answer.warning !== null && typeof warn === "function") warn(answer.warning);
      return answer.interval;
    },
    contains: (domain, value) =>
      run("contains", (r) => ({ domain: domainOf(r, domain), value: r.number(value, "value") })),
    domainText: (domain) => run("domain_text", (r) => ({ domain: domainOf(r, domain) })),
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
        values: r.doubles(values, "values"),
        dim: text("localIndex", dim, "dim"),
      }));
    },
    profileDensity: (profile) => run("profile_density", () => ({ profile: toJson(profile) })),
    drawProfile: (x, density, u) =>
      run("draw_profile", (r) => ({ x: r.doubles(x, "x"), density: r.doubles(density, "density"), u: r.doubles(u, "u") })),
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
