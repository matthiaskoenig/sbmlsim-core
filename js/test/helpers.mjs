// What the tests of the loader share: the command line of sbmlsim-core (the wasmtime host, the
// compiler), the `engine.wasm`, `mathlib.wasm` and `compiler.wasm` of its build, and compiled
// models.
//
// `SBMLSIM_CORE_CLI` is the command line to use; without it the tests build it with
// `cargo build --release -p sbmlsim-cli --features browser` (which needs `WASI_SDK_PATH`, see the README) and use
// `target/release/sbmlsim-core`. `SBMLSIM_CORE_RUNTIME` is a directory with `engine.wasm`,
// `mathlib.wasm` and `compiler.wasm`; without it the tests write those of the command line
// into a temporary one.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { Worker } from "node:worker_threads";

import { createRuntime } from "../loader.mjs";

/** The root of the repository. */
export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

let cliPath = null;

/** The path of the command line `sbmlsim-core`, built once per process. */
export function cli() {
  if (cliPath) return cliPath;
  if (process.env.SBMLSIM_CORE_CLI) {
    cliPath = process.env.SBMLSIM_CORE_CLI;
  } else {
    execFileSync("cargo", ["build", "--release", "--quiet", "-p", "sbmlsim-cli", "--features", "browser"], {
      cwd: ROOT,
      stdio: ["ignore", "inherit", "inherit"],
    });
    cliPath = path.join(ROOT, "target", "release", "sbmlsim-core");
  }
  return cliPath;
}

/** Runs the command line and gives its stdout. */
export function runCli(args, options = {}) {
  return execFileSync(cli(), args, {
    cwd: ROOT,
    maxBuffer: 1 << 30,
    stdio: ["ignore", "pipe", "inherit"],
    ...options,
  });
}

/** The temporary directories of the tests, removed when the process exits. */
const temporary = [];
process.on("exit", () => {
  for (const dir of temporary) rmSync(dir, { recursive: true, force: true });
});

/** A new temporary directory, removed when the process exits. */
export function tempDir(prefix = "sbmlsim-core-") {
  const dir = mkdtempSync(path.join(tmpdir(), prefix));
  temporary.push(dir);
  return dir;
}

let runtimeDirPath = null;

/** The directory of `engine.wasm`, `mathlib.wasm` and `compiler.wasm` of the command line. */
export function runtimeDir() {
  if (runtimeDirPath) return runtimeDirPath;
  if (process.env.SBMLSIM_CORE_RUNTIME) {
    runtimeDirPath = process.env.SBMLSIM_CORE_RUNTIME;
  } else {
    runtimeDirPath = tempDir("sbmlsim-core-runtime-");
    runCli(["runtime", "-o", runtimeDirPath]);
  }
  return runtimeDirPath;
}

/** The bytes of `engine.wasm` and `mathlib.wasm`. */
export function runtimeBytes() {
  const dir = runtimeDir();
  return {
    engine: readFileSync(path.join(dir, "engine.wasm")),
    mathlib: readFileSync(path.join(dir, "mathlib.wasm")),
  };
}

/** A runtime of the loader. */
export async function loaderRuntime(options = {}) {
  return createRuntime({ ...runtimeBytes(), ...options });
}

/** Compiles an SBML text with the command line into a new directory; gives its path. */
export function compileSbml(sbml, name = "model") {
  const dir = tempDir(`sbmlsim-core-${name}-`);
  const file = path.join(dir, "model.xml");
  writeFileSync(file, sbml);
  runCli(["compile", "--browser", file, "-o", dir]);
  return dir;
}

/** `model.wasm` and the text of `model.json` of a directory. */
export function readModel(dir) {
  return {
    wasm: readFileSync(path.join(dir, "model.wasm")),
    json: readFileSync(path.join(dir, "model.json"), "utf8"),
  };
}

/** The decay model of the tests of the wasmtime host. */
export const DECAY = path.join(ROOT, "crates", "host", "tests", "decay-model");

/** The SBML document the compiled decay model was compiled from. */
export const DECAY_SBML = path.join(ROOT, "crates", "host", "tests", "decay.xml");

/** The cell model of the tests of the C target and the kernel (`testdata/models`). */
export const CELL_SBML = path.join(ROOT, "testdata", "models", "spt_liver_cell.xml");

/** The bytes of `compiler.wasm` of the runtime, the compiler of `js/compile.mjs`. */
export function compilerWasm() {
  return readFileSync(path.join(runtimeDir(), "compiler.wasm"));
}

/**
 * The factor of the error of the engine's integration of a field which bounds its difference from
 * a record of sbmlsim (`SAFETY` of `crates/fitproblem/tests/support`, which gives its measurement).
 * The records were integrated with the steps of stock CVODES, whose first step is bounded by the
 * distance to the first output time; the engine bounds it by the distance to the stop time of the
 * segment, so its steps are others and a value which an integration reaches agrees with the record
 * within the error of the two integrations, not to its bits.
 */
export const SAFETY = 100;

/** The factor by which `tighten` tightens the tolerances of an integration. */
export const TIGHTER = 1e4;

/** The finest relative tolerance `tighten` asks for, 64 units of rounding. */
export const FINEST = 64 * Number.EPSILON;

/**
 * Tightens the tolerances of the settings of an integrator in place `TIGHTER` times, or down to
 * the relative tolerance `FINEST`: the solution the integrations of a record and of the engine
 * converge to, against which the error of the engine's integration is measured.
 */
export function tighten(settings) {
  const factor = Math.min(Math.max(settings.relative_tolerance / FINEST, 1), TIGHTER);
  settings.relative_tolerance /= factor;
  const atol = settings.absolute_tolerance;
  if ("per_state" in atol) atol.per_state = atol.per_state.map((a) => a / factor);
  else atol.scalar /= factor;
}

/** The settings of every model of a request `scan/1`, `model_settings` a map or its pairs. */
function modelSettings(request) {
  const settings = request.model_settings ?? {};
  return Array.isArray(settings) ? settings.map(([, s]) => s) : Object.values(settings);
}

/** A request `scan/1` with the tolerances of every integration tightened (`tighten`). */
export function convergedRequest(request) {
  const tight = structuredClone(request);
  tighten(tight.settings);
  modelSettings(tight).forEach(tighten);
  return tight;
}

/** A document `fitproblem/1` with the tolerances of every integration tightened (`tighten`). */
export function convergedDocument(document) {
  const tight = structuredClone(document);
  for (const group of tight.groups) {
    tighten(group.scan.settings);
    modelSettings(group.scan).forEach(tighten);
  }
  return tight;
}

/**
 * `SAFETY` times the error of the engine's integration of a field, the largest difference of its
 * values `got` at the tolerances of the record from `converged`, the ones at tightened tolerances.
 */
export function integrationError(got, converged) {
  assert.equal(got.length, converged.length);
  let error = 0;
  got.forEach((x, k) => {
    const d = Math.abs(x - converged[k]);
    if (Number.isFinite(d)) error = Math.max(error, d);
  });
  return SAFETY * error;
}

/**
 * Whether the prepared cases of the SBML Test Suite exist; with `SBMLSIM_CORE_REQUIRE_CASES` set
 * (the jobs of the suite in CI) their absence is an error instead of a skip.
 */
export function haveCases() {
  const present = existsSync(path.join(ROOT, "testdata", "cases", "00001", "case.json"));
  if (!present && process.env.SBMLSIM_CORE_REQUIRE_CASES) {
    throw new Error("testdata/cases is absent and SBMLSIM_CORE_REQUIRE_CASES is set");
  }
  return present;
}

/** A request of the contract `simulation/1`. */
export function request(fields = {}) {
  return {
    contract: "simulation/1",
    start: 0,
    end: 10,
    output: { uniform: { steps: 10 } },
    preinit: [],
    changes: [],
    steady_state: null,
    selections: [],
    settings: {
      relative_tolerance: 1e-6,
      absolute_tolerance: { scalar: 1e-12 },
      maximum_num_steps: 20000,
      maximum_time_step: 0,
      initial_time_step: 0,
      stiff: true,
      linear_solver: "auto",
      jacobian: "auto",
    },
    seed: 0,
    ...fields,
  };
}

/** A worker of the pool (`pool.mjs`) as a worker thread of Node. */
export function nodeWorker(url) {
  return new Worker(url);
}

/** `fetch` of `file:` URLs (Node's `fetch` has none): a `Response` of the bytes, a 404 without. */
export async function fileFetch(url) {
  try {
    return new Response(await readFile(fileURLToPath(new URL(url))));
  } catch {
    return new Response("", { status: 404 });
  }
}

// The bundles of the panel endpoint (`fixtures/*-bundle`, `panelbundle/8`). `events-bundle`,
// `lobule-bundle`, `protocols-bundle`, `equilibrium-bundle` and `population-bundle` are written by
// `scripts/panel_fixture.py` of sbmlsim from the declarations of `tests/data/panel_fixtures/` there
// (the project each exports and the requests whose answers of the service go into
// `service-answers.json`, keyed by `<route> <canonical body>`, each with its `route` and `request`),
// a directory replaced as a whole when sbmlsim changes (Testing in `docs/development.md` of
// sbmlsim). `panel-bundle` is kept by hand: the bundle of sbmlsim 0.24 with its variants, derived
// targets and uncertainty, which no project of sbmlsim writes and whose answers the tests compute
// on the main thread, brought to each contract by hand.

/** The key of the model of the panel bundle of the tests. */
export const PANEL_MODEL = "default-5d1a3c9e0f27";

let panelBundlePath = null;

/**
 * The panel bundle of the tests (`fixtures/panel-bundle`), copied into a temporary directory with
 * its model compiled by the command line; gives the path of its `bundle.json`.
 */
export function panelBundle() {
  if (panelBundlePath) return panelBundlePath;
  const dir = tempDir("sbmlsim-core-panel-bundle-");
  cpSync(path.join(ROOT, "js", "test", "fixtures", "panel-bundle"), dir, { recursive: true });
  const model = path.join(dir, "models", PANEL_MODEL);
  runCli(["compile", "--browser", path.join(model, "model.xml"), "-o", model]);
  panelBundlePath = path.join(dir, "bundle.json");
  return panelBundlePath;
}

/** The model of the lobule bundle of the tests, the toy lobule of sbmlsim (20 zones). */
export const LOBULE_MODEL = "lobule";

let lobuleBundlePath = null;

/**
 * The bundle of the map panel and the live figure of the toy lobule of sbmlsim
 * (`fixtures/lobule-bundle`, written by `scripts/panel_fixture.py` of sbmlsim from
 * `examples.panels.lobule:PROJECT`, with the answers of the service in `service-answers.json`),
 * copied into a temporary directory with its model compiled by the command line; gives the path of its `bundle.json`.
 */
export function lobuleBundle() {
  if (lobuleBundlePath) return lobuleBundlePath;
  const dir = tempDir("sbmlsim-core-lobule-bundle-");
  cpSync(path.join(ROOT, "js", "test", "fixtures", "lobule-bundle"), dir, { recursive: true });
  const model = path.join(dir, "models", LOBULE_MODEL);
  runCli(["compile", "--browser", path.join(model, "model.xml"), "-o", model]);
  lobuleBundlePath = path.join(dir, "bundle.json");
  return lobuleBundlePath;
}

let protocolsBundlePath = null;

/**
 * The bundle of the medium changes of the toy lobule of sbmlsim (`fixtures/protocols-bundle`,
 * written by `scripts/panel_fixture.py` of sbmlsim from `examples.panels.protocols:PROJECT`, with the
 * answers of the service to the requests of its test in `service-answers.json`), copied into a
 * temporary directory with its model compiled by the command line; gives the path of its
 * `bundle.json`.
 */
export function protocolsBundle() {
  if (protocolsBundlePath) return protocolsBundlePath;
  const dir = tempDir("sbmlsim-core-protocols-bundle-");
  cpSync(path.join(ROOT, "js", "test", "fixtures", "protocols-bundle"), dir, { recursive: true });
  const model = path.join(dir, "models", LOBULE_MODEL);
  runCli(["compile", "--browser", path.join(model, "model.xml"), "-o", model]);
  protocolsBundlePath = path.join(dir, "bundle.json");
  return protocolsBundlePath;
}

let eventsBundlePath = null;

/**
 * The bundle of the formula changes of a model with events of sbmlsim
 * (`fixtures/events-bundle`, the panel of `tests/serve/events_toy.py` of sbmlsim written by its
 * `scripts/panel_fixture.py`, with the answers
 * of the service in `service-answers.json`), copied into a temporary directory with its model
 * compiled by the command line; gives the path of its `bundle.json`.
 */
export function eventsBundle() {
  if (eventsBundlePath) return eventsBundlePath;
  const dir = tempDir("sbmlsim-core-events-bundle-");
  cpSync(path.join(ROOT, "js", "test", "fixtures", "events-bundle"), dir, { recursive: true });
  const model = path.join(dir, "models", "events_toy");
  runCli(["compile", "--browser", path.join(model, "model.xml"), "-o", model]);
  eventsBundlePath = path.join(dir, "bundle.json");
  return eventsBundlePath;
}

let equilibriumBundlePath = null;

/**
 * The bundle of the equilibrated toy of sbmlsim (`fixtures/equilibrium-bundle`, written by
 * `scripts/panel_fixture.py` of sbmlsim from `examples.panels.equilibrium:PROJECT`, with the
 * answers of the service in `service-answers.json`): runs which start from the steady state of the
 * condition the knobs set and whose time is shifted, copied into a temporary directory with its
 * model compiled by the command line; gives the path of its `bundle.json`.
 */
export function equilibriumBundle() {
  if (equilibriumBundlePath) return equilibriumBundlePath;
  const dir = tempDir("sbmlsim-core-equilibrium-bundle-");
  cpSync(path.join(ROOT, "js", "test", "fixtures", "equilibrium-bundle"), dir, { recursive: true });
  const model = path.join(dir, "models", "toy");
  runCli(["compile", "--browser", path.join(model, "model.xml"), "-o", model]);
  equilibriumBundlePath = path.join(dir, "bundle.json");
  return equilibriumBundlePath;
}

let populationBundlePath = null;

/**
 * The bundle of the population panels of sbmlsim (`fixtures/population-bundle`, written by
 * `scripts/panel_fixture.py` of sbmlsim from `tests.serve.population_toy:PROJECT`: the demo `risk`
 * of `examples.panels.population` and the population `redose`, whose simulation has a change of a
 * state of its knobs and one of every state, with the answers of the service in
 * `service-answers.json`), copied into a temporary directory with the population SBML of every
 * population compiled by the command line (`models/<key>/`); gives the path of its `bundle.json`.
 */
export function populationBundle() {
  if (populationBundlePath) return populationBundlePath;
  const dir = tempDir("sbmlsim-core-population-bundle-");
  cpSync(path.join(ROOT, "js", "test", "fixtures", "population-bundle"), dir, { recursive: true });
  const bundle = JSON.parse(readFileSync(path.join(dir, "bundle.json"), "utf8"));
  for (const entry of Object.values(bundle.models)) {
    const model = path.join(dir, entry.compiled);
    runCli(["compile", "--browser", path.join(model, "model.xml"), "-o", model]);
  }
  populationBundlePath = path.join(dir, "bundle.json");
  return populationBundlePath;
}

let drawsBundlePath = null;

/**
 * The bundle of the draws toy of sbmlsim (`fixtures/draws-bundle`, written by
 * `scripts/panel_fixture.py` of sbmlsim from `tests.serve.draws_toy:PROJECT`: a decay whose rate
 * an initial assignment draws, `k = normal(mu, 0.1)`, on a panel of the seed 7 with a band, a
 * panel of the largest seed, a population of the seed 13 and the live figures of a simulation of
 * the seed 7 and of a scan of the seed 11, with the answers of the service in
 * `service-answers.json`), copied into a temporary directory with every model compiled by the
 * command line (`models/<key>/`); gives the path of its `bundle.json`.
 */
export function drawsBundle() {
  if (drawsBundlePath) return drawsBundlePath;
  const dir = tempDir("sbmlsim-core-draws-bundle-");
  cpSync(path.join(ROOT, "js", "test", "fixtures", "draws-bundle"), dir, { recursive: true });
  const bundle = JSON.parse(readFileSync(path.join(dir, "bundle.json"), "utf8"));
  for (const entry of Object.values(bundle.models)) {
    const model = path.join(dir, entry.compiled);
    runCli(["compile", "--browser", path.join(model, "model.xml"), "-o", model]);
  }
  drawsBundlePath = path.join(dir, "bundle.json");
  return drawsBundlePath;
}

/** The `file:` URLs of `engine.wasm` and `mathlib.wasm` of the command line. */
export function runtimeUrls() {
  const dir = runtimeDir();
  return {
    engine: pathToFileURL(path.join(dir, "engine.wasm")),
    mathlib: pathToFileURL(path.join(dir, "mathlib.wasm")),
  };
}

/** The pairs of words of the result of each call of `compiler.wasm` which writes one to `out`. */
const RESULT_PAIRS = {
  compile: 2,
  compile_kernel: 2,
  export_ode: 2,
  petab_model: 2,
  petab_open: 1,
  petab_requests: 1,
  petab_evaluate: 1,
  petab_fit_open: 1,
  petab_fit_ask: 1,
  petab_fit_tell: 1,
  stats_call: 2,
};

/**
 * The exports of an instance of `compiler.wasm` with an `allocate` and a `deallocate` which
 * count the buffers a host holds, for the checks that a call frees every buffer.
 *
 * - `live` is the buffers the host holds by their address: those of `allocate` and those of the
 *   results of the calls (the buffers at the words `out` of a call which returned);
 * - `results` counts the buffers of results the host was given, so a check that they are freed
 *   is not vacuous (a call missing from `RESULT_PAIRS` gives none);
 * - `misfreed` is the frees of a buffer the host does not hold, or of another length (a free
 *   of the null pointer or of no bytes is none);
 * - `failAt(k)` makes the `k`-th allocation from now on (1 the next) give 0, a failed one;
 * - `oddWords` makes every buffer of 8 or 16 bytes (the words of a result) start at an odd
 *   address, as a buffer of `allocate`, which has the alignment of bytes, may;
 * - `overrides` replaces exports, e.g. a `compile` which throws.
 */
export function countedExports(exports, { oddWords = false, ...overrides } = {}) {
  const live = new Map();
  const misfreed = [];
  const tally = { results: 0 };
  let failing = 0;
  const counted = { ...exports };
  counted.allocate = (length) => {
    if (failing > 0 && --failing === 0) return 0;
    const shift = oddWords && (length === 8 || length === 16) ? 1 : 0;
    const raw = exports.allocate(length + shift) >>> 0;
    live.set(raw + shift, { length, raw, shift });
    return raw + shift;
  };
  counted.deallocate = (pointer, length) => {
    // the null pointer and a length of 0 are no buffer, which `deallocate` ignores
    if (pointer === 0 || length === 0) return exports.deallocate(pointer, length);
    const buffer = live.get(pointer >>> 0);
    if (buffer === undefined || buffer.length !== length) {
      misfreed.push([pointer, length]);
      return undefined;
    }
    live.delete(pointer >>> 0);
    return exports.deallocate(buffer.raw, length + buffer.shift);
  };
  for (const [name, pairs] of Object.entries(RESULT_PAIRS)) {
    if (typeof exports[name] !== "function") continue;
    counted[name] = (...args) => {
      const status = exports[name](...args);
      const view = new DataView(exports.memory.buffer, args.at(-1) >>> 0, 8 * pairs);
      for (let k = 0; k < pairs; k += 1) {
        const [pointer, length] = [view.getUint32(8 * k, true), view.getUint32(8 * k + 4, true)];
        if (pointer !== 0 && length !== 0) {
          live.set(pointer, { length, raw: pointer, shift: 0 });
          tally.results += 1;
        }
      }
      return status;
    };
  }
  Object.assign(counted, overrides);
  return {
    exports: counted,
    live,
    misfreed,
    get results() {
      return tally.results;
    },
    failAt(k) {
      failing = k;
    },
  };
}

/**
 * Grows the memory of an instance (of `compiler.wasm` or `plot.wasm`) to one page past 2 GiB
 * before it allocates a buffer the memory below has no room for, and gives an address the
 * module's `allocate` gives then: a negative `i32` (an address at or above 2^31), which every
 * JavaScript host reads unsigned. The buffers of a module which grows its memory itself (the
 * allocator of Rust's wasm32-unknown-unknown) lie above 2^31 from then on, those of wasi-libc's
 * allocator where the memory below has no room for them.
 *
 * @param {{memory: WebAssembly.Memory, allocate: (n: number) => number,
 *   deallocate: (p: number, n: number) => void}} exports the exports of the instance
 * @param {number} bytes the bytes of the probe
 * @returns {number} the address of the probe as `allocate` gives it, freed again
 */
export function growPast2GiB(exports, bytes = 16) {
  const pages = exports.memory.buffer.byteLength / 65536;
  if (pages <= 32768) exports.memory.grow(32768 + 1 - pages);
  const probe = exports.allocate(bytes);
  exports.deallocate(probe, bytes);
  return probe;
}
