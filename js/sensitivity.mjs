// The global sensitivity analysis in a JavaScript host (since 0.46.0): every function of
// `sbmlsim_core.sensitivity` of python, the Rust of the crate `sbmlsim-sensitivity` in
// `compiler.wasm`: the designs of Saltelli, the extended FAST and Morris on the unit cube, the
// estimators of their indices over every element of an output at once, and the classes of the
// IPCS of a sensitivity or an uncertainty.
//
// Plain ECMAScript without dependencies and without APIs of Node, so it runs in browsers as well:
//
//   import { createCompiler } from "sbmlsim-core/compile";
//   import { createSensitivity } from "sbmlsim-core/sensitivity";
//   const sensitivity = createSensitivity({ compiler: await createCompiler({ compiler: compilerWasm }) });
//   const points = sensitivity.saltelli(3, 1024, { seed: 1 }); // the rows of the unit cube
//   const y = points.map((x) => [x[0] + 2 * x[1] * x[2]]); // a column per element
//   const { S1, ST, S1Conf } = sensitivity.sobolIndices(y, 3, { seed: 2 });
//   sensitivity.classify([0.6, -0.15, NaN]); // ["high", "low", null]
//
// The functions are those of python with their names in camelCase (`sobol_indices` is
// `sobolIndices`), their values and their errors (`calls.mjs`): the required arguments of python
// in its order, then an object of its optional and keyword-only arguments in camelCase (`seed`,
// `secondOrder`, `confLevel`, `numResamples`, `resamples`, `kind`, ...). A seed is an integer or a
// `BigInt` of `[0, 2^64)`; a design without a seed is not scrambled (`sobolSequence`,
// `saltelli`, where python takes `seed=None`). The dictionaries of indices have their keys in
// camelCase (`S1Conf`, `muStar`). The estimators run on one thread, whose values are the bits of
// python on any number of threads, so the option `threads` of python has no counterpart. A value
// python refuses throws a `SensitivityError` with the message of python and `kind`, the class of
// its exception.

import { createCalls } from "./calls.mjs";

/** A value the sensitivity analysis refuses, with the message of python and its class. */
export class SensitivityError extends Error {
  /**
   * @param {string} kind the class of the exception of python, `ValueError`
   * @param {string} message the message of python
   */
  constructor(kind, message) {
    super(message);
    this.name = "SensitivityError";
    /** The class of the exception python raises for the value. */
    this.kind = kind;
  }
}

/** The options of the bootstrap of an estimator. */
const BOOTSTRAP = { confLevel: "number", numResamples: "integer", seed: "seed", resamples: "array" };

/**
 * The functions of `sbmlsim_core.sensitivity`: the name of python, its required arguments
 * (`name:kind`) and its options by their names in camelCase.
 */
const FUNCTIONS = {
  sobol_sequence: [["d:integer", "n:integer"], { seed: "seed", skip: "integer" }],
  saltelli: [["d:integer", "n:integer"], { seed: "seed", secondOrder: "boolean", skip: "integer" }],
  fast_sample: [["d:integer", "n:integer"], { m: "integer", seed: "seed", phases: "array" }],
  morris_sample: [["d:integer", "trajectories:integer"], { levels: "integer", seed: "seed!" }],
  sobol_indices: [["y:array", "d:integer"], { secondOrder: "boolean", ...BOOTSTRAP }],
  fast_indices: [["y:array", "d:integer"], { m: "integer", ...BOOTSTRAP }],
  morris_effects: [["cube:array", "y:array"], { levels: "integer", ...BOOTSTRAP }],
  classify: [["values:array"], { kind: "text" }],
  classification_symbols: [["values:array"], { kind: "text" }],
};

/**
 * The sensitivity analysis of a compiler: every function of `sbmlsim_core.sensitivity` of python
 * by its name in camelCase and its constant `CLASSES`.
 *
 * @param {{compiler: {exports: WebAssembly.Exports}}} options the compiler of `createCompiler`
 *   (`compile.mjs`) of a `compiler.wasm` built with the feature `sensitivity`, the default
 * @returns {object} the functions and the constants, synchronous
 */
export function createSensitivity({ compiler } = {}) {
  if (!compiler) throw new TypeError("createSensitivity needs the compiler of createCompiler");
  const sensitivity = createCalls({
    compiler,
    call: "sensitivity_call",
    feature: "sensitivity",
    ErrorClass: SensitivityError,
    functions: FUNCTIONS,
  });
  const classes = Object.fromEntries(
    Object.entries(sensitivity.CLASSES).map(([name, list]) => [name, Object.freeze(list.map(Object.freeze))]),
  );
  sensitivity.CLASSES = Object.freeze(classes);
  return Object.freeze(sensitivity);
}
