// The calls of the analyses of `compiler.wasm` which `sensitivity.mjs` and `chaos.mjs` share
// (since 0.46.0): a function of python as a function of JavaScript, its arguments as the JSON and
// the doubles of one call of the C ABI (`sensitivity_call`, `chaos_call` of `crates/wasm/src`) and
// its answer decoded.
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
//
// Plain ECMAScript without dependencies and without APIs of Node.

import { withBuffers } from "./compile.mjs";

/** Whether this host stores numbers little-endian, as WebAssembly does. */
const LITTLE_ENDIAN = new Uint8Array(new Float64Array([1]).buffer)[7] === 0x3f;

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
class Request {
  constructor(name) {
    this.name = name;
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
      for (const element of item) walk(typeof element === "bigint" ? Number(element) : element, depth + 1);
    };
    walk(value, 0);
    return this.push(Float64Array.from(flat), shape);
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
const KINDS = {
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
};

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

/** The value of an answer of JavaScript: its arrays of doubles, its keys in camelCase. */
function decode(value, values) {
  if (Array.isArray(value)) return value.map((item) => decode(item, values));
  if (isDoubles(value)) return shaped(values, value.at, value.shape);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [camel(key), decode(item, values)]));
  }
  return value;
}

/** Whether a value is an object of options: a plain object. */
function isOptions(value) {
  return value !== null && typeof value === "object" && Object.getPrototypeOf(value) === Object.prototype;
}

/**
 * The functions of python of one call of the C ABI of a compiler, by their names in camelCase,
 * and its constants (`{"function": "constants"}`), frozen.
 *
 * @param {object} options
 * @param {{exports: WebAssembly.Exports}} options.compiler the compiler of `createCompiler`
 * @param {string} options.call the export of the call, e.g. `sensitivity_call`
 * @param {string} options.feature the feature of `sbmlsim-wasm` which builds it
 * @param {Function} options.ErrorClass the class of an error, `new ErrorClass(kind, message)`
 * @param {object} options.functions the name of python of every function, its required
 *   arguments (`name:kind`) and its options by their names in camelCase (a kind ending in `!` is
 *   required)
 * @returns {object} the functions and the constants
 */
export function createCalls({ compiler, call, feature, ErrorClass, functions }) {
  const exports = compiler?.exports;
  const missing = ["allocate", "deallocate", "memory", call].filter((name) => exports?.[name] === undefined);
  if (missing.length > 0) {
    throw new Error(`compiler.wasm does not export ${missing.join(", ")}: it is built without the feature ${feature}`);
  }
  /** Runs the call of a request: the decoded answer, or the error thrown. */
  const run = (request, json) => {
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
    return decode(parsed, toDoubles(doubles));
  };
  const module = {};
  for (const [name, [positional, options = {}]] of Object.entries(functions)) {
    const parameters = positional.map((parameter) => parameter.split(":"));
    const jsName = camel(name);
    const fn = (...args) => {
      const request = new Request(jsName);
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
        json[parameter] = KINDS[kind](request, args[k], parameter);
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
        json[snake(option)] = KINDS[kind](request, value, option);
      }
      return run(request, json);
    };
    Object.defineProperty(fn, "name", { value: jsName });
    module[jsName] = fn;
  }
  const constants = run(new Request("constants"), { function: "constants" });
  return Object.assign(module, constants);
}
