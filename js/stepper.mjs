// The stepper of the JavaScript host (since 0.49.0): a model of an instance of `engine.wasm`
// advanced from a given state one interval at a time, which `instance.stepper()` of `loader.mjs`
// makes, with the members of the stepper of python (`sbmlsim_core.Stepper`) in camelCase:
//
//   const stepper = instance.stepper({ settings, changes, seed }); // settings of simulation/1,
//                                                             // every field left out at its
//                                                             // default; changes {id: value} or
//                                                             // pairs; seed of the draws of
//                                                             // distrib (a number or a BigInt)
//   const { state, time, steps, rejected } = stepper.advance(t1, { state, t0 });
//   stepper.setState(state, time); stepper.setParameters({ k: 2 });
//   stepper.setValues({ "[S]": 2, Vext: 0.3 });              // by selection, in their order
//   const values = stepper.values(["time", "[S]", "R", "S'", "uec(R, S)"]); // a Float64Array
//   const copy = stepper.copy();                             // a copy by its state
//   stepper.close();                                         // releases it in its instance
//
// The steppers of an instance live in its memory (at most `MAX_STEPPERS`) and advance on its
// thread, one call at a time; the exports of `engine.wasm` are documented in
// `crates/engine/src/exports/stepper.rs`. An error the engine answers is an `EngineError` of its
// kind, a trap of the engine marks the instance as a simulation does.
//
// Plain ECMAScript without dependencies and without APIs of Node.

import { EngineError, UnsupportedError } from "./loader.mjs";

/** The most steppers an instance holds at once (`MAX_STEPPERS` of `crates/abi`). */
export const MAX_STEPPERS = 65536;

/** The exports of `engine.wasm` a stepper calls. */
export const STEPPER_EXPORTS = [
  "engine_stepper_new",
  "engine_stepper_advance",
  "engine_stepper_set_state",
  "engine_stepper_state",
  "engine_stepper_parameters",
  "engine_stepper_set_parameters",
  "engine_stepper_set_values",
  "engine_stepper_readout",
  "engine_stepper_values",
  "engine_stepper_copy",
  "engine_stepper_release",
];

/** The token of the constructor, which only `instance.stepper()` and `copy()` hold. */
const TOKEN = Symbol("stepper");

/** The pairs of id and value of an object, a `Map` or an iterable of pairs, each value a number. */
function pairsOf(values, what) {
  let pairs;
  if (values instanceof Map) pairs = [...values];
  else if (values !== null && typeof values === "object" && typeof values[Symbol.iterator] === "function") {
    pairs = [...values];
  } else if (values !== null && typeof values === "object") pairs = Object.entries(values);
  else throw new TypeError(`${what} are neither an object nor pairs of id and value`);
  for (const pair of pairs) {
    if (!Array.isArray(pair) || pair.length !== 2 || typeof pair[0] !== "string") {
      throw new TypeError(`${what} are no pairs of an id and a value`);
    }
  }
  return pairs;
}

/** The values of a state as a `Float64Array`. */
function doublesOf(values, what) {
  if (values instanceof Float64Array) return values;
  if (Array.isArray(values) || ArrayBuffer.isView(values)) return Float64Array.from(values, Number);
  throw new TypeError(`${what} is no array of numbers`);
}

/** The selection of every value of the state of a description, `[S]` of a concentration. */
function stateIdsOf(description) {
  return description.states.map((state) =>
    state.kind?.species?.stores_concentration ? `[${state.id}]` : state.id,
  );
}

/**
 * Creates a stepper of an instance (`instance.stepper()`, see the module comment). Throws an
 * `UnsupportedError` for an engine without steppers, a `TypeError` for changes which are none, a
 * `RangeError` for a seed which is no integer of `[0, 2^64)` and an `EngineError` of the kind
 * `request` for what the engine refuses (a model with draws of distrib and no seed among it).
 */
export function createStepper(instance, { settings = {}, changes = {}, seed } = {}) {
  if (!STEPPER_EXPORTS.every((name) => typeof instance.exports[name] === "function")) {
    throw new UnsupportedError("this engine has no steppers");
  }
  if (settings === null || typeof settings !== "object" || Array.isArray(settings)) {
    throw new TypeError("the settings of a stepper are no object");
  }
  const pairs = pairsOf(changes, "the changes of a stepper");
  for (const [id, value] of pairs) {
    if (typeof value !== "number" || !Number.isFinite(value)) {
      throw new TypeError(`the change of ${id} is ${value}, no finite number`);
    }
  }
  let input = JSON.stringify({ settings, changes: pairs });
  if (seed !== undefined && seed !== null) {
    // the digits of the seed, of 64 bits, which a double does not hold past 2^53
    const valid =
      typeof seed === "bigint" ? seed >= 0n && seed < 2n ** 64n : Number.isSafeInteger(seed) && seed >= 0;
    if (!valid) throw new RangeError(`the seed of a stepper is an integer of [0, 2^64), not ${seed}`);
    input = `${input.slice(0, -1)},"seed":${seed.toString()}}`;
  }
  const code = instance.call(instance.exports.engine_stepper_new, input);
  const { header, values } = instance.valuesOutput(code, "engine_stepper_new");
  const shared = {
    instance,
    stateIds: stateIdsOf(instance.description),
    parameterIds: instance.description.parameters.map((p) => p.id),
    parameterIndex: new Map(),
  };
  instance.description.parameters.forEach((p, at) => {
    if (!shared.parameterIndex.has(p.id)) shared.parameterIndex.set(p.id, at);
  });
  return new Stepper(TOKEN, shared, header, values);
}

/** A model advanced from a given state one interval at a time, see the module comment. */
export class Stepper {
  constructor(token, shared, { stepper, time }, state) {
    if (token !== TOKEN) throw new TypeError("use instance.stepper()");
    this._shared = shared;
    this._id = stepper;
    this._time = time;
    this._state = state;
    this._readout = null;
    this._closed = false;
  }

  /** The selection of every value of the state: `[S]` of a species which stores its concentration. */
  get stateIds() {
    return [...this._shared.stateIds];
  }

  /** The ids of the parameters of the model, in their order. */
  get parameterIds() {
    return [...this._shared.parameterIds];
  }

  /** The state, a new `Float64Array` in the order of `stateIds`. */
  get state() {
    this._check();
    return Float64Array.from(this._state);
  }

  /** The time of the state. */
  get time() {
    this._check();
    return this._time;
  }

  /** The parameters, a new `Float64Array` in the order of `parameterIds`. */
  get parameters() {
    const instance = this._instance();
    const code = instance.guard(() => instance.exports.engine_stepper_parameters(this._id));
    return instance.valuesOutput(code, "engine_stepper_parameters").values;
  }

  /**
   * Integrates from `state` at `t0` (the state and the time of the stepper without them) to `t1`
   * and gives `{ state, time, steps, rejected }`; the stepper holds that state afterwards.
   */
  advance(t1, { state, t0 } = {}) {
    const instance = this._instance();
    const y = state === undefined || state === null ? this._state : doublesOf(state, "the state");
    const start = t0 === undefined || t0 === null ? this._time : Number(t0);
    const ptr = instance.writeDoubles(y);
    const code = instance.guard(() =>
      instance.exports.engine_stepper_advance(this._id, ptr, y.length, start, Number(t1)),
    );
    const { header, values } = instance.valuesOutput(code, "engine_stepper_advance");
    this._state = values;
    this._time = header.time;
    return { state: Float64Array.from(values), time: header.time, steps: header.steps, rejected: header.rejected };
  }

  /** Sets the state and its time (the time of the stepper without one), without integrating. */
  setState(state, time) {
    const instance = this._instance();
    const y = Float64Array.from(doublesOf(state, "the state"));
    const t = time === undefined || time === null ? this._time : Number(time);
    const ptr = instance.writeDoubles(y);
    const code = instance.guard(() => instance.exports.engine_stepper_set_state(this._id, ptr, y.length, t));
    instance.valuesOutput(code, "engine_stepper_set_state");
    this._state = y;
    this._time = t;
  }

  /** Sets parameters by their id (an object, a `Map` or pairs) for the advances after it. */
  setParameters(values) {
    const instance = this._instance();
    const pairs = pairsOf(values, "the parameters");
    const flat = new Float64Array(2 * pairs.length);
    pairs.forEach(([id, value], i) => {
      const at = this._shared.parameterIndex.get(id);
      if (at === undefined) {
        throw new EngineError("request", `model ${instance.description.id} has no parameter ${id}`);
      }
      flat[2 * i] = at;
      flat[2 * i + 1] = typeof value === "number" ? value : NaN;
    });
    const ptr = instance.writeDoubles(flat);
    const code = instance.guard(() =>
      instance.exports.engine_stepper_set_parameters(this._id, ptr, pairs.length),
    );
    instance.valuesOutput(code, "engine_stepper_set_parameters");
  }

  /**
   * Sets values by selection (an object, a `Map` or pairs), one after the other in their order:
   * `S` the amount of a species, `[S]` its concentration (converted with the size of its
   * compartment at that point), any other id the value of its entity; a compartment keeps the
   * amounts of the species which store their amount (a species which stores its concentration
   * keeps it). Each value a finite number.
   */
  setValues(values) {
    const instance = this._instance();
    const pairs = pairsOf(values, "the values");
    for (const [id, value] of pairs) {
      if (typeof value !== "number" || !Number.isFinite(value)) {
        throw new TypeError(`the value of ${id} is ${value}, no finite number`);
      }
    }
    const code = instance.guard(() => {
      const bytes = instance.encoder.encode(JSON.stringify(pairs));
      const ptr = instance.inputBuffer(bytes.length);
      new Uint8Array(instance.memory.buffer, ptr, bytes.length).set(bytes);
      return instance.exports.engine_stepper_set_values(this._id, ptr, bytes.length);
    });
    const { header, values: state } = instance.valuesOutput(code, "engine_stepper_set_values");
    this._state = state;
    this._time = header.time;
  }

  /**
   * The values of the selections at the time and the state of the stepper, a `Float64Array` in
   * their order: the selections of a simulation, the rates of change `X'` and the elasticities
   * `uec(R, S)` (see `Readout` of the engine); the selections are resolved once and kept for the
   * reads of the same ones.
   */
  values(selections) {
    const instance = this._instance();
    if (!Array.isArray(selections) || !selections.every((id) => typeof id === "string")) {
      throw new TypeError("the selections are no array of ids");
    }
    const key = JSON.stringify(selections);
    if (this._readout !== key) {
      const code = instance.guard(() => {
        const bytes = instance.encoder.encode(key);
        const ptr = instance.inputBuffer(bytes.length);
        new Uint8Array(instance.memory.buffer, ptr, bytes.length).set(bytes);
        return instance.exports.engine_stepper_readout(this._id, ptr, bytes.length);
      });
      this._readout = null;
      instance.valuesOutput(code, "engine_stepper_readout");
      this._readout = key;
    }
    const code = instance.guard(() => instance.exports.engine_stepper_values(this._id));
    return instance.valuesOutput(code, "engine_stepper_values").values;
  }

  /** A copy by its state in the same instance, which advances with the bits of this one. */
  copy() {
    const instance = this._instance();
    const code = instance.guard(() => instance.exports.engine_stepper_copy(this._id));
    const { header, values } = instance.valuesOutput(code, "engine_stepper_copy");
    return new Stepper(TOKEN, this._shared, header, values);
  }

  /** Releases the stepper in its instance; a repeated close is harmless. */
  close() {
    if (this._closed) return;
    this._closed = true;
    const { instance } = this._shared;
    if (!instance.trapped) instance.guard(() => instance.exports.engine_stepper_release(this._id));
  }

  /** Throws for a closed stepper. */
  _check() {
    if (this._closed) throw new EngineError("request", "the stepper is closed");
  }

  /** The instance of an open stepper which did not trap. */
  _instance() {
    this._check();
    const { instance } = this._shared;
    if (instance.trapped) {
      throw new EngineError("internal", "the instance trapped before and is not used again");
    }
    return instance;
  }
}
