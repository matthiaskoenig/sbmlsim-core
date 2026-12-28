// The calls of the analyses of `compiler.wasm` which `stats.mjs`, `sampling.mjs`,
// `sensitivity.mjs`, `chaos.mjs` and `uncertainty.mjs` share (since 0.46.0): a function of
// python as a function of JavaScript, its arguments as the JSON and the doubles of one call of
// the C ABI (`stats_call`, `sampling_call`, `sensitivity_call`, `chaos_call` of
// `crates/wasm/src`) and its answer decoded. This is the one place the wire format of these calls
// is written and read.
//
// - The required arguments of python are the arguments of the function, in its order; every
//   optional or keyword-only argument of python is a key of an object of options after them, in
//   camelCase. An option `undefined` or `null` takes the default of python.
// - An array is any array of numbers (a typed array included), nested arrays are the dimensions of
//   numpy and a number alone is an array of no dimension, read in the order numpy ravels it; a
//   vector of a result is a `Float64Array`, a matrix an array of `Float64Array` rows, a tuple of
//   python an array, a dictionary an object with its keys in camelCase, `None` `null`.
// - An argument python refuses throws the error class of the module with the message of python and
//   `kind`, the class of the exception of python; an argument of a type python refuses throws a
//   `TypeError`.
// - A number which crosses as JSON and not as its bits (a number of a distribution, a reference)
//   writes `NaN` and the infinities as the strings `"nan"`, `"inf"` and `"-inf"` (`toJson`), which
//   a reader takes as the double only where its contract has a double (`double`), never as an SId,
//   a label or a target.
//
// Plain ECMAScript without dependencies and without APIs of Node.

import { withBuffers } from "./compile.mjs";

/** Whether this host stores numbers little-endian, as WebAssembly does. */
export const LITTLE_ENDIAN = new Uint8Array(new Float64Array([1]).buffer)[7] === 0x3f;

/** The smallest and the largest integer of python a function takes, an `i64`. */
const I64 = [-(2n ** 63n), 2n ** 63n - 1n];

/** The largest seed, of 64 bits. */
const U64_MAX = 2n ** 64n - 1n;

/** A name of python of a name in camelCase: `secondOrder` is `second_order`. */
export function snake(name) {
  return name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);
}

/** A name in camelCase of a name of python. */
export function camel(name) {
  return name.replace(/_([a-z0-9])/g, (_, letter) => letter.toUpperCase());
}

/** The doubles of the arguments of a call and the JSON which refers to them. */
export class Request {
  /**
   * @param {string} name the function, for a message
   * @param {object} [options]
   * @param {boolean} [options.bigints] whether an array may hold `BigInt`s, converted to doubles
   *   (the statistics refuse them, as they did before 0.46.0)
   */
  constructor(name, { bigints = true } = {}) {
    this.name = name;
    this.bigints = bigints;
    this.chunks = [];
    this.length = 0;
  }

  /** The values as `{at, shape}` of the request, in the order numpy ravels them. */
  doubles(value, what) {
    const shape = [];
    const flat = [];
    const ragged = () => new TypeError(`${this.name}(): the nested arrays of ${what} are not of one shape`);
    const walk = (item, depth) => {
      if (typeof item === "number" || typeof item === "boolean") {
        if (depth !== shape.length) throw ragged();
        flat.push(Number(item));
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
      if (isView && typeof item[0] !== "bigint") {
        if (depth !== shape.length - 1) throw ragged();
        for (let k = 0; k < item.length; k += 1) flat.push(item[k]);
        return;
      }
      for (const element of item) {
        walk(this.bigints && typeof element === "bigint" ? Number(element) : element, depth + 1);
      }
    };
    walk(value, 0);
    return this.push(Float64Array.from(flat), shape);
  }

  /** A vector of numbers alone, as `{at, shape}`; `what` is the whole subject of a message. */
  vector(values, what) {
    const isView = ArrayBuffer.isView(values) && !(values instanceof DataView);
    if (!isView && !Array.isArray(values)) throw new TypeError(`${what} is an array of numbers`);
    const flat = Float64Array.from(values, (x) => {
      if (typeof x !== "number") throw new TypeError(`${what} is an array of numbers`);
      return x;
    });
    return this.push(flat, [flat.length]);
  }

  /** A double alone; a boolean is 1 or 0, as `float` of python converts it. */
  number(value, what) {
    if (typeof value !== "number" && typeof value !== "boolean") {
      throw new TypeError(`${this.name}(): ${what} is a number`);
    }
    return this.push(Float64Array.of(Number(value)), []);
  }

  /** Adds values of a shape: their `{at, shape}`. */
  push(values, shape) {
    const at = this.length;
    this.chunks.push(values);
    this.length += values.length;
    return { at, shape };
  }

  /** An integer as its digits, of `i64` (`u64` of a seed). */
  integer(value, what, max = I64[1]) {
    let big;
    if (typeof value === "bigint") {
      big = value;
    } else if (Number.isSafeInteger(value)) {
      big = BigInt(value);
    } else {
      throw new TypeError(`${this.name}(): ${what} is an integer`);
    }
    if (big < I64[0] || big > max) {
      throw new RangeError(`${this.name}(): ${what} ${big} is past the integers it takes`);
    }
    return big.toString();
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

/** The JSON of an argument of a kind, its doubles added to the request. */
export const KINDS = Object.freeze({
  /** numbers of any shape */
  array: (request, value, what) => request.doubles(value, what),
  number: (request, value, what) => request.number(value, what),
  integer: (request, value, what) => request.integer(value, what),
  seed: (request, value, what) => request.integer(value, what, U64_MAX),
  boolean: (request, value, what) => {
    if (typeof value !== "boolean") throw new TypeError(`${request.name}(): ${what} is a boolean`);
    return value;
  },
  text: (request, value, what) => {
    if (typeof value !== "string") throw new TypeError(`${request.name}(): ${what} is a string`);
    return value;
  },
  /** texts, each as `String` writes it (`str` of python) */
  strings: (request, value, what) => {
    if (value === null || typeof value === "string" || typeof value[Symbol.iterator] !== "function") {
      throw new TypeError(`${request.name}(): ${what} is an array of strings`);
    }
    return Array.from(value, String);
  },
});

/**
 * The JSON of a value which crosses as JSON and not as its bits: a double JSON cannot hold as
 * its string (`"nan"`, `"inf"`, `"-inf"`), a `BigInt` as its digits, `undefined` as `null`.
 */
export function toJson(value) {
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

/** The strings of the doubles JSON cannot hold. */
const NON_FINITE = Object.freeze({ inf: Infinity, "-inf": -Infinity, nan: NaN });

/**
 * A value of JSON at a position where its contract has a double: the string of a double JSON
 * cannot hold is that double, every other value is itself. Only a reader which knows the
 * position calls it, so an SId `inf` stays the text it is.
 */
export function double(value) {
  return typeof value === "string" && Object.hasOwn(NON_FINITE, value) ? NON_FINITE[value] : value;
}

/** A seed of 53 bits of `crypto.getRandomValues`, which a double holds exactly. */
export function drawSeed() {
  // the upper 53 of 64 random bits: one shift of one word, no arithmetic on random numbers
  const [word] = globalThis.crypto.getRandomValues(new BigUint64Array(1));
  return Number(word >> 11n);
}

/**
 * The digits of a seed of the draws of distrib, an integer of `[0, 2^64)`: a `BigInt`, or a
 * number up to 2^53 (a double holds no integer past it exactly); `undefined` for none.
 *
 * @param {bigint|number|undefined|null} seed the seed
 * @param {string} what the seed in words, for the error
 * @returns {string|undefined} its digits
 * @throws {RangeError} for anything else
 */
export function seedDigits(seed, what) {
  if (seed === undefined || seed === null) return undefined;
  const valid =
    typeof seed === "bigint" ? seed >= 0n && seed <= U64_MAX : Number.isSafeInteger(seed) && seed >= 0;
  if (!valid) {
    throw new RangeError(`${what} is an integer of [0, 2^64), a bigint past 2^53, not ${String(seed)}`);
  }
  return seed.toString();
}

/** The mask of 64 bits of the arithmetic of a seed. */
const U64_MASK = (1n << 64n) - 1n;

/** The SplitMix64 finalizer of a value of 64 bits. */
function mix64(value) {
  let z = value & U64_MASK;
  z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & U64_MASK;
  z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & U64_MASK;
  return z ^ (z >> 31n);
}

/**
 * The seed of the simulation `index` of a run of many from the seed of the run: `child_seed` of
 * `sbmlsim_abi::draws`, the seed itself for the simulation 0, else the SplitMix64 finalizer of the
 * seed plus the one of the index times the golden ratio of 64 bits. It is the seed of the point
 * `index` of a scan, the condition `index` of a fit and the experiment `index` of a PEtab problem,
 * so a host which runs the simulations of a run one by one draws what the run draws.
 *
 * @param {bigint|number} seed the seed of the run, an integer of `[0, 2^64)`
 * @param {bigint|number} index the index of the simulation, a whole number
 * @returns {bigint} the seed of the simulation
 * @throws {RangeError} for a seed or an index which is no such integer
 */
export function childSeed(seed, index) {
  const digits = seedDigits(seed, "the seed of a run");
  if (digits === undefined) throw new RangeError("the seed of a run is an integer of [0, 2^64), not none");
  const parent = BigInt(digits);
  const valid = typeof index === "bigint" ? index >= 0n : Number.isSafeInteger(index) && index >= 0;
  if (!valid) throw new RangeError(`the index of a simulation is a whole number, not ${String(index)}`);
  const at = BigInt(index);
  if (at === 0n) return parent;
  return mix64(parent + mix64(at * 0x9e3779b97f4a7c15n));
}

/** The JSON of an object `text` with the field `seed` of the digits `digits`, unchanged without. */
export function withSeed(text, digits) {
  if (digits === undefined) return text;
  return text === "{}" ? `{"seed":${digits}}` : `${text.slice(0, -1)},"seed":${digits}}`;
}

// A seed of a request or an answer is a `u64` of JSON, which a double holds exactly only up to
// 2^53, and the child seeds of the conditions of a document are almost all past it. The text of
// JSON carries such an integer as a string of a mark and its digits from the parse to the
// reviver, and from the replacer back to the text. The mark is U+0001, which JSON writes as an
// escape, and 64 random bits of the call, so no string of the value holds it but by a chance of
// 2^-64.

/** A field "seed" of an integer of 16 digits or more, past the integers a double holds or close. */
const BIG_SEED = /("seed"\s*:\s*)([0-9]{16,})(?=\s*[,}\]])/g;

/** The mark of a call: its text as a string of JavaScript and as an escape of JSON. */
function u64Mark() {
  const bits = Array.from(globalThis.crypto.getRandomValues(new Uint32Array(2)), (word) =>
    word.toString(16).padStart(8, "0"),
  ).join("");
  return { text: `\u0001u64:${bits}:`, json: `\\u0001u64:${bits}:` };
}

/** An integer of the digits `digits`: a number up to 2^53, a `BigInt` past it. */
function integerOf(digits) {
  const value = Number(digits);
  return Number.isSafeInteger(value) ? value : BigInt(digits);
}

/**
 * The value of the JSON `text`, as `JSON.parse`, whose fields `seed` past 2^53 are `BigInt`s of
 * their exact value, not the double nearest them; `stringifyJson` writes them back as they were.
 *
 * @param {string} text the JSON
 * @returns {any} its value
 */
export function parseJson(text) {
  BIG_SEED.lastIndex = 0;
  if (!BIG_SEED.test(text)) return JSON.parse(text);
  const mark = u64Mark();
  return JSON.parse(text.replace(BIG_SEED, (_, field, digits) => `${field}"${mark.json}${digits}"`), (_key, value) =>
    typeof value === "string" && value.startsWith(mark.text) ? integerOf(value.slice(mark.text.length)) : value,
  );
}

/**
 * The JSON text of `value`, as `JSON.stringify`, which writes a `BigInt` as the number of its
 * digits (a seed of `u64` past 2^53, see `parseJson`), where `JSON.stringify` throws.
 *
 * @param {any} value the value
 * @param {(key: string, value: any) => any} [replacer] a replacer of `JSON.stringify`, before
 * @returns {string} its JSON
 */
export function stringifyJson(value, replacer) {
  let mark;
  const text = JSON.stringify(value, function replace(key, item) {
    const replaced = replacer === undefined ? item : replacer.call(this, key, item);
    if (typeof replaced !== "bigint") return replaced;
    mark ??= u64Mark();
    return `${mark.text}${replaced}`;
  });
  if (mark === undefined) return text;
  return text.replaceAll(new RegExp(`"\\${mark.json}(-?[0-9]+)"`, "g"), "$1");
}

/** The doubles of the little-endian bytes of an answer. */
function toDoubles(bytes) {
  if (LITTLE_ENDIAN) return new Float64Array(bytes.buffer, bytes.byteOffset, bytes.length / 8);
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
  return Float64Array.from({ length: bytes.length / 8 }, (_, k) => view.getFloat64(8 * k, true));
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

/**
 * The value of an answer of JavaScript: its arrays of doubles, its keys renamed by `key`
 * (camelCase by default) and every other value of a key through `item(key, value)`.
 */
function decode(value, values, key, item, name = "") {
  if (Array.isArray(value)) return value.map((element) => decode(element, values, key, item));
  if (isDoubles(value)) return shaped(values, value.at, value.shape);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value).map(([k, element]) => [key(k), decode(element, values, key, item, k)]),
    );
  }
  return item(name, value);
}

/**
 * The call of an export of a compiler: `(request, json) => answer`, the answer decoded, or the
 * error of the call thrown.
 *
 * @param {object} options
 * @param {{exports: WebAssembly.Exports}} options.compiler the compiler of `createCompiler`
 * @param {string} options.call the export of the call, e.g. `sampling_call`
 * @param {string} options.feature the feature of `sbmlsim-wasm` which builds it
 * @param {Function} options.ErrorClass the class of an error, `new ErrorClass(kind, message)`
 * @param {(key: string) => string} [options.key] the name of a key of the answer, camelCase by
 *   default
 * @param {(key: string, value: unknown) => unknown} [options.item] a value of the answer which is
 *   no array and no object by the key it is the value of, itself by default
 * @returns {(request: Request, json: object) => unknown} the call
 */
export function createCall({ compiler, call, feature, ErrorClass, key = camel, item = (_, value) => value }) {
  const exports = compiler?.exports;
  const missing = ["allocate", "deallocate", "memory", call].filter((name) => exports?.[name] === undefined);
  if (missing.length > 0) {
    throw new Error(`compiler.wasm does not export ${missing.join(", ")}: it is built without the feature ${feature}`);
  }
  return (request, json) => {
    const text = new TextEncoder().encode(JSON.stringify(json));
    const bytes = request.bytes();
    // every buffer of the call is freed whatever happens, the words read little-endian
    const { status, answer, doubles } = withBuffers(exports, "compiler.wasm", (buffers) => {
      const input = buffers.put(text);
      const values = buffers.put(bytes);
      const out = buffers.allocate(16);
      const status = exports[call](...input, ...values, out);
      const [answer, doubles] = buffers.results(out, 2);
      return { status, answer, doubles };
    });
    const parsed = JSON.parse(new TextDecoder().decode(answer));
    if (status !== 1) {
      if (parsed.kind === "TypeError") throw new TypeError(parsed.message);
      throw new ErrorClass(parsed.kind, parsed.message);
    }
    return decode(parsed, toDoubles(doubles), key, item);
  };
}

/** Whether a value is an object of options: a plain object. */
function isOptions(value) {
  return value !== null && typeof value === "object" && Object.getPrototypeOf(value) === Object.prototype;
}

/**
 * The functions of python of one call of the C ABI of a compiler, by their names in camelCase,
 * and its constants (`{"function": "constants"}`).
 *
 * @param {object} options
 * @param {{exports: WebAssembly.Exports}} options.compiler the compiler of `createCompiler`
 * @param {string} options.call the export of the call, e.g. `sensitivity_call`
 * @param {string} options.feature the feature of `sbmlsim-wasm` which builds it
 * @param {Function} options.ErrorClass the class of an error, `new ErrorClass(kind, message)`
 * @param {object} options.functions the name of python of every function, its required
 *   arguments (`name:kind`) and its options by their names in camelCase (a kind ending in `!` is
 *   required)
 * @param {object} [options.kinds] kinds of arguments of the module besides (or in place of) the
 *   ones of `KINDS`
 * @param {boolean} [options.bigints] whether an array may hold `BigInt`s
 * @returns {object} the functions and the constants
 */
export function createCalls({ compiler, call, feature, ErrorClass, functions, kinds = {}, bigints = true }) {
  const run = createCall({ compiler, call, feature, ErrorClass });
  const all = { ...KINDS, ...kinds };
  const module = {};
  for (const [name, [positional, options = {}]] of Object.entries(functions)) {
    const parameters = positional.map((parameter) => parameter.split(":"));
    const jsName = camel(name);
    const fn = (...args) => {
      const request = new Request(jsName, { bigints });
      let given = {};
      if (args.length === parameters.length + 1 && (isOptions(args.at(-1)) || args.at(-1) === undefined)) {
        given = args.pop() ?? {};
      }
      if (args.length !== parameters.length) {
        throw new TypeError(
          `${jsName}() takes ${parameters.length} arguments and an object of options, not ${args.length} arguments`,
        );
      }
      const json = { function: name };
      parameters.forEach(([parameter, kind], k) => {
        json[parameter] = all[kind](request, args[k], parameter);
      });
      const unknown = Object.keys(given).filter((key) => !Object.hasOwn(options, key));
      if (unknown.length > 0) throw new TypeError(`${jsName}(): unknown options ${unknown.join(", ")}`);
      for (const [option, spec] of Object.entries(options)) {
        const required = spec.endsWith("!");
        const kind = required ? spec.slice(0, -1) : spec;
        const value = given[option];
        if (value === undefined || value === null) {
          if (required) throw new TypeError(`${jsName}() needs the option ${option}`);
          continue;
        }
        json[snake(option)] = all[kind](request, value, option);
      }
      return run(request, json);
    };
    Object.defineProperty(fn, "name", { value: jsName });
    module[jsName] = fn;
  }
  const constants = run(new Request("constants"), { function: "constants" });
  return Object.assign(module, constants);
}

/**
 * Calls a function of `compiler.wasm` of one buffer of JSON which writes two buffers to four
 * words (`fitproblem_build`, `fitproblem_plans`, `fitproblem_compile` of `crates/wasm/src`): the
 * input written as `text`, the answer the text of the first buffer and the bytes of the second
 * one, or the error of `fail(json)` of the JSON of the first buffer of a call which answered 0.
 *
 * @param {{exports: object}} compiler an instance of `compiler.wasm`, a compiler of `compile.mjs`
 * @param {string} name the export
 * @param {string} text the JSON of the input
 * @param {(json: object) => Error} fail the error of a call which failed
 * @returns {{text: string, bytes: Uint8Array}} the answer
 */
export function callJson(compiler, name, text, fail) {
  const exports = compiler?.exports;
  if (typeof exports?.[name] !== "function") {
    throw new Error(`compiler.wasm does not export ${name}`);
  }
  return withBuffers(exports, "compiler.wasm", (buffers) => {
    const [pointer, length] = buffers.put(new TextEncoder().encode(text));
    const out = buffers.allocate(16);
    const status = exports[name](pointer, length, out);
    const [first, second] = buffers.results(out, 2);
    const answer = new TextDecoder().decode(first);
    if (status !== 1) throw fail(JSON.parse(answer));
    return { text: answer, bytes: second };
  });
}

/** The doubles of little-endian bytes. */
export function doublesOf(bytes) {
  if (bytes.length === 0) return new Float64Array(0);
  if (LITTLE_ENDIAN) return new Float64Array(bytes.buffer, bytes.byteOffset, bytes.length / 8);
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
  return Float64Array.from({ length: bytes.length / 8 }, (_, k) => view.getFloat64(8 * k, true));
}

/** The little-endian bytes of doubles, the arrays one after the other. */
export function bytesOf(arrays) {
  const n = arrays.reduce((sum, values) => sum + values.length, 0);
  const all = new Float64Array(n);
  let at = 0;
  for (const values of arrays) {
    all.set(values, at);
    at += values.length;
  }
  if (!LITTLE_ENDIAN) {
    const view = new DataView(all.buffer);
    for (let k = 0; k < n; k += 1) view.setFloat64(8 * k, all[k], true);
  }
  return new Uint8Array(all.buffer);
}

/**
 * The results of simulations as `compiler.wasm` reads them (`petab_fit_tell`,
 * `fitproblem_fit_tell`): the shape of every table, or its error and the kind of the error, as
 * JSON and the values of the tables one after the other as the little-endian bytes of their
 * doubles.
 */
export function encodeResults(simulated) {
  const tables = [];
  const results = simulated.map((result) => {
    if (result.error !== undefined) {
      return result.kind === undefined ? { error: String(result.error) } : { error: String(result.error), kind: result.kind };
    }
    tables.push(result.values);
    if (result.sensitivities) {
      tables.push(result.sensitivities.values);
      return { columns: result.columns, n_rows: result.nRows, sensitivities: result.sensitivities.parameters };
    }
    return { columns: result.columns, n_rows: result.nRows };
  });
  return { results, bytes: bytesOf(tables) };
}

/**
 * The question of a round of the observables of the host (sbmlsim's `Custom`) as
 * `compiler.wasm` asks it (`scan_ask`, `fitproblem_fit_ask`): its JSON and the bytes of its
 * numbers, as `{ observables, points: [{ index, time, columns: { symbol: Float64Array } }],
 * scalars }`.
 */
export function questionOf(observe, bytes) {
  const numbers = doublesOf(bytes);
  let at = 0;
  const next = (n) => {
    const slice = numbers.slice(at, at + n);
    at += n;
    return slice;
  };
  const points = observe.points.map(({ index, time, columns }) => {
    const t = next(time);
    return { index, time: t, columns: Object.fromEntries(columns.map(([symbol, n]) => [symbol, next(n)])) };
  });
  return { observables: observe.observables, points, scalars: observe.scalars };
}

/**
 * The answer of a round of the observables of the host as `compiler.wasm` takes it
 * (`scan_observed`, `fitproblem_fit_observed`): `{ values: { id: [value of every point] },
 * errors: [{ observable, index, message }] }` as its JSON, which counts the values of every
 * point, and their bytes.
 */
export function encodeObserved({ values = {}, errors = [], ...rest }) {
  const unknown = Object.keys(rest);
  if (unknown.length > 0) throw new TypeError(`unknown keys of the answer ${unknown.join(", ")}`);
  const arrays = [];
  const observables = Object.entries(values).map(([id, points]) => [
    id,
    Array.from(points, (value) => {
      const array = typeof value === "number" ? [value] : Array.from(value);
      arrays.push(array);
      return array.length;
    }),
  ]);
  return { input: new TextEncoder().encode(JSON.stringify({ observables, errors })), bytes: bytesOf(arrays) };
}

/**
 * The JSON text of the input of a call of a document `fitproblem/1` (`fitproblem_build`,
 * `fitproblem_analysis_open`, ...): `{"document", "models", ...extra}`, the document as its text
 * so its mappings keep their order, a model as its SBML or `{sbml, description}`.
 *
 * @param {object|string} document the document or its JSON text
 * @param {Record<string, string|{sbml: string, description?: object}>} models the models by id
 * @param {object} [extra] further keys of the input, an `undefined` one left out
 * @returns {string} the JSON text
 */
export function documentInput(document, models, extra = {}) {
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
 * Calls an export of `compiler.wasm` of words `head` and buffers `inputs` which writes two
 * buffers to four words (`fitproblem_fit_ask`, `fitproblem_analysis_tell`, ...): the JSON of the
 * first buffer (`null` for an empty one) and the bytes of the second one, or the error of
 * `fail(json)` of a call which answered 0.
 *
 * @param {{exports: object}} compiler an instance of `compiler.wasm`
 * @param {string} name the export
 * @param {number[]} head the words before the buffers, a handle
 * @param {Uint8Array[]} inputs the buffers
 * @param {(json: object) => Error} fail the error of a call which failed
 * @returns {{json: object|null, bytes: Uint8Array}} the answer
 */
export function callHandle(compiler, name, head, inputs, fail) {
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
    return { json: text === "" ? null : parseJson(text), bytes: second };
  });
}

/** A number of an answer of `compiler.wasm`: a number, or `"NaN"`, `"inf"` and `"-inf"`. */
export function answerNumber(value) {
  if (value === "NaN") return NaN;
  if (value === "inf") return Infinity;
  if (value === "-inf") return -Infinity;
  return value;
}

/**
 * Drives a computation of `compiler.wasm` of a handle ask/tell, until it is done
 * (`fitproblem_fit_*`, `fitproblem_analysis_*`): `<prefix>_ask` asks for simulations, which
 * `simulate(simulations, models)` resolves to their results (`models` the request whose models
 * simulate them, `"cost"` or `"evaluation"` where the answer names it), told by `<prefix>_tell`,
 * or for the observables of the host, which `observe(question, models)` answers, told by
 * `<prefix>_observed`; `stop()` true stops it at its next step (`<prefix>_stop`), and
 * `asked(answer)` is called with every ask which is not the last (the `progress` of a sampling
 * is a field of it). With
 * `runFails`, an exception of `simulate` or `observe` fails the run which asked
 * (`<prefix>_fail`, its error as `name: message`), as a run of a native fit whose host fails,
 * and the computation goes on with the next run; without, it is thrown.
 *
 * @param {{exports: object}} compiler an instance of `compiler.wasm`
 * @param {string} prefix the prefix of the exports
 * @param {number} handle the handle of the computation
 * @param {{simulate: Function, observe?: Function, stop?: () => boolean, asked?: (answer:
 *   object) => void, fail: (json: object) => Error, noObserve: () => Error, runFails?:
 *   boolean}} host the host
 * @returns {Promise<object>} the `done` of the last ask
 */
export async function askTell(
  compiler,
  prefix,
  handle,
  { simulate, observe, stop, asked, fail, noObserve, runFails = false },
) {
  const failRun = (error) => {
    if (!runFails) throw error;
    const message = new TextEncoder().encode(`${error?.name ?? "Error"}: ${error?.message ?? error}`);
    callHandle(compiler, `${prefix}_fail`, [handle], [message], fail);
  };
  for (;;) {
    if (stop?.()) compiler.exports[`${prefix}_stop`]?.(handle);
    const { json: answer, bytes } = callHandle(compiler, `${prefix}_ask`, [handle], [], fail);
    if (answer.done !== undefined) return answer.done;
    asked?.(answer);
    if (answer.observe !== undefined) {
      if (typeof observe !== "function") throw noObserve();
      let answered;
      try {
        answered = await observe(questionOf(answer.observe, bytes), answer.models);
      } catch (error) {
        failRun(error);
        continue;
      }
      const observed = encodeObserved(answered);
      callHandle(compiler, `${prefix}_observed`, [handle], [observed.input, observed.bytes], fail);
      continue;
    }
    let results;
    try {
      results = await simulate(answer.simulate, answer.models);
    } catch (error) {
      failRun(error);
      continue;
    }
    const encoded = encodeResults(results);
    const told = new TextEncoder().encode(JSON.stringify({ results: encoded.results }));
    callHandle(compiler, `${prefix}_tell`, [handle], [told, encoded.bytes], fail);
  }
}
