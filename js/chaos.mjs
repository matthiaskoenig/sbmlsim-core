// The polynomial chaos expansion in a JavaScript host (since 0.46.0): every function of
// `sbmlsim_core.chaos` of python, the Rust of the crate `sbmlsim-chaos` in `compiler.wasm`: the
// multi-indices of a truncated basis, its design matrix, the surrogate an expansion is and the
// fit of an expansion to every element of an output, with the choice of its degree by the
// corrected leave-one-out error and the Sobol indices of its coefficients.
//
// Plain ECMAScript without dependencies and without APIs of Node, so it runs in browsers as well:
//
//   import { createCompiler } from "sbmlsim-core/compile";
//   import { createChaos } from "sbmlsim-core/chaos";
//   const chaos = createChaos({ compiler: await createCompiler({ compiler: compilerWasm }) });
//   const fit = chaos.fit(u, y, { degree: 5, parameters: ["ka", "ke"] }); // u: a row per point
//   fit.firstOrder; // a Float64Array row per parameter, a column per element
//   const surrogate = chaos.predict(points, fit.multiIndices, fit.coefficients);
//
// The functions are those of python with their names in camelCase (`design_matrix` is
// `designMatrix`), their values and their errors (`calls.mjs`): the required arguments of python
// in its order, then an object of its keyword arguments in camelCase (`q`, `maxInteraction`,
// `degree`, `parameters`). The result of `fit` has the keys of python in camelCase
// (`multiIndices`, `candidateLoo`, `firstOrder`, `totalOrder`, `secondOrder`, ...); the
// multi-indices, the counts and the degrees are arrays of integers. A function runs on one
// thread, whose values are the bits of python on any number of threads, so the option `threads`
// of python has no counterpart. A value python refuses throws a `ChaosError` with the message of
// python and `kind`, the class of its exception.

import { createCalls } from "./calls.mjs";

/** A value the expansion refuses, with the message of python and its class. */
export class ChaosError extends Error {
  /**
   * @param {string} kind the class of the exception of python, `ValueError`
   * @param {string} message the message of python
   */
  constructor(kind, message) {
    super(message);
    this.name = "ChaosError";
    /** The class of the exception python raises for the value. */
    this.kind = kind;
  }
}

/**
 * The functions of `sbmlsim_core.chaos`: the name of python, its required arguments
 * (`name:kind`) and its options by their names in camelCase.
 */
const FUNCTIONS = {
  expansion: [["d:integer", "degree:integer"], { q: "number", maxInteraction: "integer" }],
  supported: [["n:integer", "terms:integer"]],
  design_matrix: [["u:array", "multi_indices:array"]],
  predict: [["u:array", "multi_indices:array", "coefficients:array"]],
  fit: [
    ["u:array", "y:array"],
    { degree: "integer", q: "number", maxInteraction: "integer", parameters: "strings" },
  ],
};

/**
 * The expansion of a compiler: every function of `sbmlsim_core.chaos` of python by its name in
 * camelCase and its constants (`MAX_TERMS`, `POINTS_PER_TERM`, `RANK_TOLERANCE`).
 *
 * @param {{compiler: {exports: WebAssembly.Exports}}} options the compiler of `createCompiler`
 *   (`compile.mjs`) of a `compiler.wasm` built with the feature `chaos`, the default
 * @returns {object} the functions and the constants, synchronous
 */
export function createChaos({ compiler } = {}) {
  if (!compiler) throw new TypeError("createChaos needs the compiler of createCompiler");
  return Object.freeze(
    createCalls({ compiler, call: "chaos_call", feature: "chaos", ErrorClass: ChaosError, functions: FUNCTIONS }),
  );
}
