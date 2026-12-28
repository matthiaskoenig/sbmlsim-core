// The store of the results of the analyses of a PEtab problem (since 0.81.0), the contract
// `results/1`: one JSON document of the identity of the problem and of the answers of `fit`,
// `profile`, `sample`, `predictEnsemble` (the kind `ensemble`) and `select` of a problem of
// `petab.mjs`, and of any other analysis as an opaque
// value, which python (`sbmlsim_core.results`) and Rust (`sbmlsim_petab::results`) read and
// write as well.
//
// Plain ECMAScript without dependencies and without APIs of Node, so it runs in browsers as well:
//
//   import { loadResults, saveResults } from "sbmlsim-core/results";
//   const fit = await problem.fit({ starts: 20, sampling: "prior" });
//   const text = saveResults({ problem, entries: [{ kind: "fit", value: fit }] });
//   const { entries } = loadResults(text, { problem }); // entries[0].value is the fit again
//
// Every number reads back as the double it was: an array of doubles (a `Float64Array`, and an
// array of them of equal lengths) is the object `{"f64": "<base64>", "shape": [...]}` of its
// little-endian bytes, a number which is not finite the same object of the shape `[]`.

import { LITTLE_ENDIAN, parseJson, stringifyJson } from "./calls.mjs";
import { analysisValue, ensembleValue, sampleValue, selectValue } from "./petab.mjs";

/** The contract of a store. */
export const RESULTS_CONTRACT = "results/1";

/** The kinds of the answers a store reads into the values of `petab.mjs`. */
export const RESULT_KINDS = Object.freeze(["fit", "profile", "sample", "ensemble", "select"]);

/** The contract of the answer of a sampling, which a stored sampling carries. */
const SAMPLE_CONTRACT = "sample/1";

/** The key of an array of doubles. */
const F64 = "f64";

/** A store which is refused, or the results of another problem. */
export class ResultsError extends Error {
  constructor(message) {
    super(message);
    this.name = "ResultsError";
  }
}

/** The alphabet of base64 (RFC 4648), as the codes of its characters. */
const ALPHABET = new TextEncoder().encode("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/");

/**
 * The base64 of bytes, with `=` padding: `Uint8Array.prototype.toBase64` where the host has
 * it, else written into the bytes of its text at once, which `btoa` of a string of the bytes
 * is many times slower than for the megabytes of a sampling.
 */
function base64Of(bytes) {
  if (typeof bytes.toBase64 === "function") return bytes.toBase64();
  const out = new Uint8Array(4 * Math.ceil(bytes.length / 3));
  let at = 0;
  let i = 0;
  for (; i + 2 < bytes.length; i += 3) {
    const word = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
    out[at++] = ALPHABET[word >>> 18];
    out[at++] = ALPHABET[(word >>> 12) & 63];
    out[at++] = ALPHABET[(word >>> 6) & 63];
    out[at++] = ALPHABET[word & 63];
  }
  if (i < bytes.length) {
    const two = i + 1 < bytes.length;
    const word = (bytes[i] << 16) | (two ? bytes[i + 1] << 8 : 0);
    out[at++] = ALPHABET[word >>> 18];
    out[at++] = ALPHABET[(word >>> 12) & 63];
    out[at++] = two ? ALPHABET[(word >>> 6) & 63] : 61;
    out[at++] = 61;
  }
  return new TextDecoder().decode(out);
}

/** The little-endian bytes of doubles, their bits as they are. */
function bytesOfDoubles(values) {
  if (LITTLE_ENDIAN) return new Uint8Array(values.buffer, values.byteOffset, values.byteLength);
  const bytes = new Uint8Array(8 * values.length);
  const view = new DataView(bytes.buffer);
  for (let k = 0; k < values.length; k += 1) view.setFloat64(8 * k, values[k], true);
  return bytes;
}

/** The object of an array of doubles of a shape: an array of one dimension has no shape. */
function columnOf(values, shape) {
  const column = { [F64]: base64Of(bytesOfDoubles(values)) };
  if (shape.length !== 1) column.shape = shape;
  return column;
}

/**
 * The shape of a `Float64Array` or of nested arrays of them of equal lengths, its rows appended
 * to `parts` in row-major order; `null` (and `parts` as it was) for any other value.
 */
function shapeOf(value, parts) {
  if (value instanceof Float64Array) {
    parts.push(value);
    return [value.length];
  }
  if (!Array.isArray(value) || value.length === 0) return null;
  const mark = parts.length;
  let shape = null;
  for (const item of value) {
    const inner = shapeOf(item, parts);
    if (inner === null || (shape !== null && (inner.length !== shape.length || inner.some((n, k) => n !== shape[k])))) {
      parts.length = mark;
      return null;
    }
    shape = inner;
  }
  return [value.length, ...shape];
}

/** The doubles and the shape of a `Float64Array` or of nested arrays of them, else `null`. */
function doublesOf(value) {
  const parts = [];
  const shape = shapeOf(value, parts);
  return shape === null ? null : { parts, shape };
}

/** The JSON of a value of a store, see the module. */
function encode(value) {
  if (value === undefined || value === null) return null;
  if (typeof value === "number") return Number.isFinite(value) ? value : columnOf(Float64Array.of(value), []);
  if (typeof value !== "object") return value;
  const doubles = doublesOf(value);
  if (doubles !== null) {
    const all = new Float64Array(doubles.parts.reduce((sum, part) => sum + part.length, 0));
    let at = 0;
    for (const part of doubles.parts) {
      all.set(part, at);
      at += part.length;
    }
    return columnOf(all, doubles.shape);
  }
  if (ArrayBuffer.isView(value)) return Array.from(value, encode);
  if (Array.isArray(value)) return value.map(encode);
  return Object.fromEntries(
    Object.entries(value)
      .filter(([, item]) => item !== undefined)
      .map(([key, item]) => [key, encode(item)]),
  );
}

/** The doubles of the base64 of an array of doubles, their bits as they are. */
function doublesOfBase64(text) {
  let binary;
  try {
    binary = atob(text);
  } catch {
    throw new ResultsError("`f64` is no base64 of doubles");
  }
  if (binary.length % 8 !== 0) {
    throw new ResultsError(`\`f64\` holds ${binary.length} bytes, which are no whole doubles of 8 bytes`);
  }
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  if (LITTLE_ENDIAN) return new Float64Array(bytes.buffer);
  const view = new DataView(bytes.buffer);
  return Float64Array.from({ length: bytes.length / 8 }, (_, k) => view.getFloat64(8 * k, true));
}

/**
 * The value of the JSON of a store: an array of doubles a `Float64Array` (nested arrays of them
 * of a shape of several dimensions), or with `plain` nested arrays of numbers, the form of the
 * answers of `compiler.wasm`.
 */
function decode(value, plain) {
  if (value === null || typeof value !== "object") return value;
  if (Array.isArray(value)) return value.map((item) => decode(item, plain));
  if (!Object.hasOwn(value, F64)) {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, decode(item, plain)]));
  }
  const { [F64]: text, shape, ...rest } = value;
  const unknown = Object.keys(rest);
  if (unknown.length > 0) throw new ResultsError(`an array of doubles has no field ${unknown[0]}`);
  if (typeof text !== "string") throw new ResultsError("`f64` holds no text of base64");
  const doubles = doublesOfBase64(text);
  const sizes = shape ?? [doubles.length];
  if (!Array.isArray(sizes) || sizes.some((n) => !Number.isSafeInteger(n) || n < 0)) {
    throw new ResultsError(`the shape ${JSON.stringify(shape)} is no list of sizes`);
  }
  const size = sizes.reduce((product, n) => product * n, 1);
  if (size !== doubles.length) {
    throw new ResultsError(`the shape [${sizes.join(", ")}] holds ${size} doubles, \`f64\` ${doubles.length}`);
  }
  if (sizes.length === 0) return doubles[0];
  const nest = (from, dims) => {
    if (dims.length === 1) {
      const row = doubles.subarray(from, from + dims[0]);
      return plain ? Array.from(row) : row;
    }
    const stride = dims.slice(1).reduce((product, n) => product * n, 1);
    return Array.from({ length: dims[0] }, (_, k) => nest(from + k * stride, dims.slice(1)));
  };
  return nest(0, sizes);
}

/** The name in snake case of a name in camel case: `polishStatus` is `polish_status`. */
function snake(name) {
  return name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);
}

/** A value with every key in snake case, the methods of a sampling as well. */
function snakeValue(value, names = new Set()) {
  if (Array.isArray(value)) return value.map((item) => snakeValue(item, names));
  if (value === null || typeof value !== "object" || ArrayBuffer.isView(value)) return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, item]) => [
      snake(key),
      names.has(key) && typeof item === "string" ? snake(item) : snakeValue(item, names),
    ]),
  );
}

/** The doubles of an array of numbers. */
function doubles(values) {
  return values instanceof Float64Array ? values : Float64Array.from(values);
}

/** A run of `fit` as a store holds it, the `FitRun` of `sbmlsim-petab`. */
function storedRun(run) {
  return {
    start: doubles(run.start),
    x: doubles(run.x),
    objective: run.objective,
    cost: run.cost,
    status: run.status,
    polish_status: run.polishStatus ?? null,
    iterations: run.iterations,
    evaluations: run.evaluations,
    jacobians: run.jacobians,
    seconds: run.seconds,
    simulations: run.simulations,
    offset: run.offset,
    trace: doubles(run.trace),
    error: run.error ?? null,
  };
}

/** A run of a store as `fit` gives it. */
function runValue(run) {
  const value = {
    x: Float64Array.from(run.x),
    objective: run.objective,
    cost: run.cost,
    iterations: run.iterations,
    evaluations: run.evaluations,
    jacobians: run.jacobians,
    status: run.status,
    polishStatus: run.polish_status ?? null,
    start: Float64Array.from(run.start),
    trace: Float64Array.from(run.trace),
    error: run.error ?? null,
  };
  for (const key of ["offset", "simulations", "seconds"]) {
    if (run[key] !== undefined && run[key] !== null) value[key] = run[key];
  }
  return value;
}

/** A sampling of `sample` as a store holds it, the `SampleAnswer` of `sbmlsim-petab`. */
function storedSample(sample) {
  const { diagnostics } = sample;
  return {
    contract: SAMPLE_CONTRACT,
    parameters: sample.parameters,
    scales: sample.scales,
    lower: doubles(sample.lower),
    upper: doubles(sample.upper),
    method: snake(sample.method),
    chains: sample.chains.map((chain) => ({
      x: chain.x.map(doubles),
      log_posterior: doubles(chain.logPosterior),
      log_prior: doubles(chain.logPrior),
      beta: chain.beta,
      acceptance: chain.acceptance,
    })),
    swap_rates: doubles(sample.swapRates),
    iterations: sample.iterations,
    evaluations: sample.evaluations,
    stopped: sample.stopped,
    diagnostics: {
      burn_in: diagnostics.burnIn,
      burn_ins: diagnostics.burnIns,
      converged: diagnostics.converged,
      autocorrelation: doubles(diagnostics.autocorrelation),
      ess: doubles(diagnostics.ess),
      rhat: doubles(diagnostics.rhat ?? []),
    },
    // what the No-U-Turn sampler reports of its chains, which only its answers have
    ...(sample.nuts
      ? {
          nuts: {
            tuned: sample.nuts.tuned,
            divergences: sample.nuts.divergences,
            step_size: doubles(sample.nuts.stepSize),
            gradients: sample.nuts.gradients,
          },
        }
      : {}),
    values: sample.chains.map((chain) => chain.values.map(doubles)),
    settings: snakeValue(sample.settings, new Set(["method", "betaInit", "massMatrix"])),
    seconds: sample.seconds,
  };
}

/** The answer of `select/1` of an answer of `select`, as Rust and python hold it. */
function storedSelect(answer) {
  return {
    method: snake(answer.method),
    criterion: answer.criterion,
    threshold: answer.threshold,
    hierarchical: answer.hierarchical ?? false,
    candidates: answer.candidates.map((candidate) => ({
      id: candidate.id,
      subspace: candidate.subspace,
      problem: candidate.problem ?? null,
      step: candidate.step,
      predecessor: candidate.predecessor,
      parameters: candidate.parameters,
      estimated: [...candidate.estimated],
      inner_parameters: [...(candidate.innerParameters ?? [])],
      x: doubles(candidate.x),
      objective: candidate.objective,
      n_estimated: candidate.nEstimated,
      n_measurements: candidate.nMeasurements,
      n_priors: candidate.nPriors,
      criteria: { ...candidate.criteria },
      runs: candidate.runs.map((run) => ({
        start: run.start,
        objective: run.objective,
        status: run.status,
        iterations: run.iterations,
        evaluations: run.evaluations,
        x: doubles(run.x),
        error: run.error,
      })),
      error: candidate.error,
    })),
    steps: answer.steps.map((step) => ({ ...step, method: step.method == null ? null : snake(step.method) })),
    ranking: answer.ranking.map(({ id, criterion, delta, weight }) => ({ id, criterion, delta, weight })),
    selected: answer.selected,
    stop: snake(answer.stop),
    fit: {
      starts: answer.fit.starts,
      seed: answer.fit.seed,
      sampling: answer.fit.sampling,
      optimizer: snakeValue(answer.fit.optimizer, new Set(["algorithm"])),
    },
    seconds: answer.seconds,
  };
}

/** The value of an answer of a kind as a store holds it. */
function storedValue(kind, value) {
  switch (kind) {
    case "fit": {
      const stored = { runs: value.runs.map(storedRun), seconds: value.seconds };
      const inner = value.innerParameters ?? value.runs[0]?.innerParameters ?? [];
      if (inner.length > 0) stored.inner_parameters = [...inner];
      return stored;
    }
    case "profile":
      return snakeValue(value);
    case "sample":
      return storedSample(value);
    case "ensemble":
      // the failures as the pairs of Rust and python
      return { ...value, failures: value.failures.map(({ member, message }) => [member, message]) };
    case "select":
      return storedSelect(value);
    default:
      return value;
  }
}

/** The answer of a kind of the value a store holds, as the method of `petab.mjs` gives it. */
function answerOf(kind, stored) {
  switch (kind) {
    case "fit": {
      const value = decode(stored, true);
      const inner = value.inner_parameters ?? [];
      const runs = value.runs.map((run) => ({ ...runValue(run), innerParameters: [...inner] }));
      // the best run as `fit` takes it: the lowest objective, the first of equal ones
      const best = runs.reduce((a, b) => (b.objective < a.objective || Number.isNaN(a.objective) ? b : a));
      return { ...best, seconds: value.seconds, runs };
    }
    case "profile":
      return analysisValue(decode(stored, true));
    case "sample": {
      const value = decode(stored, true);
      return sampleValue(value, value.seconds);
    }
    case "ensemble": {
      const value = decode(stored, true);
      return ensembleValue(value, value.seconds ?? null);
    }
    case "select": {
      const value = decode(stored, true);
      return selectValue(value, value.seconds);
    }
    default:
      return decode(stored, false);
  }
}

/** The identity of a problem: of a `PetabProblem` of `openPetab`, or an identity as it is. */
function identityOf(problem) {
  const identity = problem?.identity ?? problem;
  if (
    identity === null ||
    typeof identity !== "object" ||
    typeof identity.digest !== "string" ||
    typeof identity.engine !== "string" ||
    !Array.isArray(identity.parameters)
  ) {
    throw new TypeError("problem is a problem of openPetab or its identity {digest, engine, parameters}");
  }
  return { digest: identity.digest, engine: identity.engine, parameters: [...identity.parameters] };
}

/**
 * The JSON of a store of results (`results/1`): the identity of the problem and its entries,
 * every answer of `fit`, `profile`, `sample`, `predictEnsemble` (`ensemble`) and `select` as
 * python and Rust read it, and every other
 * kind as it is, its typed arrays and numbers to the bit.
 *
 * @param {object} store
 * @param {object} store.problem the problem of `openPetab`, or its `identity`
 * @param {{kind: string, name?: string, value: any}[]} store.entries the answers: of a kind of
 *   `RESULT_KINDS` the answer of that method, of any other kind a value of JSON with typed
 *   arrays and numbers which are not finite
 * @returns {string} the JSON
 */
export function saveResults({ problem, entries = [] } = {}) {
  const identity = identityOf(problem);
  if (!Array.isArray(entries)) throw new TypeError("entries is a list of {kind, name, value}");
  const stored = entries.map(({ kind, name, value }, k) => {
    if (typeof kind !== "string" || kind === "") throw new TypeError(`the entry ${k} has no kind`);
    const entry = { kind };
    if (name !== undefined && name !== null) entry.name = String(name);
    entry.value = encode(storedValue(kind, value));
    return entry;
  });
  return stringifyJson({ contract: RESULTS_CONTRACT, problem: identity, entries: stored });
}

/**
 * Reads a store of results (`results/1`): every answer of `fit`, `profile`, `sample`,
 * `ensemble` and `select` as that
 * method gives it, every other kind with its arrays of doubles as `Float64Array`s.
 *
 * With a `problem`, a store of another problem (another digest of its files or other estimated
 * parameters) is refused, unless `check` is `false`; a store of another version of the engine
 * is read, with a warning in `warnings`, since its results may differ in their last digits from
 * the ones of this engine.
 *
 * @param {string} text the JSON of the store
 * @param {object} [options]
 * @param {object} [options.problem] the problem of `openPetab` (or its `identity`) the store is
 *   checked against
 * @param {boolean} [options.check] whether a store of another problem is refused (true)
 * @returns {{contract: string, problem: {digest: string, engine: string, parameters: string[]},
 *   entries: {kind: string, name: string|null, value: any}[], warnings: string[]}} the store
 * @throws {ResultsError} for a text which is no store of `results/1` and a store of another
 *   problem
 */
export function loadResults(text, { problem, check = true } = {}) {
  let document;
  try {
    document = parseJson(text);
  } catch (error) {
    throw new ResultsError(`${RESULTS_CONTRACT}: the store is no JSON: ${error.message}`);
  }
  if (document === null || typeof document !== "object" || Array.isArray(document)) {
    throw new ResultsError(`${RESULTS_CONTRACT}: the store is no object`);
  }
  if (document.contract !== RESULTS_CONTRACT) {
    throw new ResultsError(
      document.contract === undefined
        ? `${RESULTS_CONTRACT}: the store has no contract`
        : `${RESULTS_CONTRACT}: the contract ${JSON.stringify(document.contract)} is not ${RESULTS_CONTRACT}`,
    );
  }
  const stored = identityOf(document.problem);
  const warnings = [];
  if (problem !== undefined && problem !== null) {
    const identity = identityOf(problem);
    if (check && stored.digest !== identity.digest) {
      throw new ResultsError(
        `${RESULTS_CONTRACT}: the store holds the results of the problem ${stored.digest}, not of this one, ${identity.digest}`,
      );
    }
    if (check && stored.parameters.join("\u0000") !== identity.parameters.join("\u0000")) {
      throw new ResultsError(
        `${RESULTS_CONTRACT}: the store estimates the parameters ${stored.parameters.join(", ")}, the problem ${identity.parameters.join(", ")}`,
      );
    }
    if (stored.engine !== identity.engine) {
      warnings.push(`the results are of the engine ${stored.engine}, this one is ${identity.engine}`);
    }
  }
  if (!Array.isArray(document.entries)) throw new ResultsError(`${RESULTS_CONTRACT}: the store has no entries`);
  const entries = document.entries.map(({ kind, name, value }, k) => {
    if (typeof kind !== "string") throw new ResultsError(`${RESULTS_CONTRACT}: the entry ${k} has no kind`);
    try {
      return { kind, name: name ?? null, value: answerOf(kind, value) };
    } catch (error) {
      if (error instanceof ResultsError) throw new ResultsError(`${RESULTS_CONTRACT}: entries[${k}]: ${error.message}`);
      throw new ResultsError(`${RESULTS_CONTRACT}: entries[${k}] is no answer of ${kind}: ${error.message}`);
    }
  });
  return { contract: RESULTS_CONTRACT, problem: stored, entries, warnings };
}
