// The entry of the inline build of the JavaScript host (`node build.mjs`): one classic script, an
// IIFE with the global `sbmlsimCore`, for a page which embeds everything it runs, e.g. the app of
// a model which sbmlsim writes as one HTML file, which opens from `file://` as well. Such a page
// has no module to import, no URL of a worker script and nothing to fetch, so:
//
// - the workers of the pool run the worker of this package from a `blob:` URL of its source,
//   which the build embeds (`WORKER_SOURCE`, `worker.mjs` with `loader.mjs` as one classic
//   script), as classic workers, which a page of an opaque origin starts as well;
// - `createInlineEndpoint` serves the files of a bundle from memory: the bundle as its JSON text
//   or an object and its compiled models as bytes keyed by their path in the bundle,
//   `models/<key>/model.wasm` and `models/<key>/model.json`, and takes the runtime as bytes.
//
// The python package `sbmlsim-core` ships the build as `sbmlsim_core.web.script()` together with
// the runtime (`sbmlsim_core.runtime_wasm()`), so a page and the models compiled in python are of
// one release.

import { stringifyJson } from "./calls.mjs";
import { BUNDLE_CONTRACT, CORE_VERSION, ENGINE, createPanelEndpoint } from "./panels.mjs";

export { BUNDLE_CONTRACT, CORE_VERSION, ENGINE };

// the renderer of the figures, `sbmlsimCore.loadPlot(bytes)` with the bytes of `plot.wasm`
// (`sbmlsim_core.plot_wasm()`), which a page which embeds everything gets from python, and the
// figures of a fit, `sbmlsimCore.createFitPlots({ plot })`
export { FIT_PLOTS, Plot, PlotError, createFitPlots, loadPlot } from "./plot.mjs";

// the interaction layer of a figure, `sbmlsimCore.attachFigure(container, plot, spec)`
export { FigureHandle, attachFigure, formatValue } from "./figure.mjs";

// the page script of a static report, `sbmlsimCore.hydrateFigures(document, { wasm })`, and
// `sbmlsimCore.figureSpec(document.currentScript, spec)`, which the script of the spec of a
// figure beside the page calls (since 0.74.0)
export { figureSpec, hydrateFigures } from "./hydrate.mjs";

// a problem of PEtab v2 in a page (since 0.39.0): `sbmlsimCore.openPetab({ compiler, runtime, files })` with
// `sbmlsimCore.createCompiler({ compiler })` and `sbmlsimCore.createRuntime({ engine, mathlib })`
// of the bytes of `sbmlsim_core.runtime_wasm()`; `sbmlsimCore.createPool({ engine, mathlib,
// createWorker })` is the other simulator `openPetab` takes (since 0.75.0), with which the
// simulations of every step of a fit run on workers instead of on the caller, as a page which
// fits a problem needs: `createInlineEndpoint` makes one of its own for its panels and hands it
// to nobody
export { CompileError, createCompiler } from "./compile.mjs";
export { createRuntime } from "./loader.mjs";
export { PetabError, openPetab } from "./petab.mjs";
export { createPool } from "./pool.mjs";

// the store of the results of a problem (since 0.81.0): `sbmlsimCore.saveResults({ problem,
// entries })` and `sbmlsimCore.loadResults(text, { problem })`, the contract `results/1` which
// python and Rust read and write as well
export { RESULTS_CONTRACT, ResultsError, loadResults, saveResults } from "./results.mjs";

// the statistics of the analyses (since 0.43.0): `sbmlsimCore.createStats({ compiler })` with the
// compiler of `sbmlsimCore.createCompiler`
export { StatsError, createStats } from "./stats.mjs";

// the sampling, the global sensitivity analysis, the polynomial chaos expansion and the propagation
// of uncertainty (since 0.46.0): `sbmlsimCore.createSampling({ compiler })`,
// `sbmlsimCore.createSensitivity({ compiler })`, `sbmlsimCore.createChaos({ compiler })` and
// `sbmlsimCore.createUncertainty({ compiler })` with the compiler of `sbmlsimCore.createCompiler`
export { SamplingError, createSampling } from "./sampling.mjs";
export { SensitivityError, createSensitivity } from "./sensitivity.mjs";
export { ChaosError, createChaos } from "./chaos.mjs";
export { UncertaintyError, createUncertainty } from "./uncertainty.mjs";

// the summaries of a sample of a population panel (since 0.65.0): `sbmlsimCore.boxStats(values)`
// and `sbmlsimCore.histogram(values, bins)`, the box and the histogram sbmlsim computes, by their bits
export { boxStats, histogram } from "./summary.mjs";

/** The source of the worker of the pool as one classic script, embedded by the build. */
// eslint-disable-next-line no-undef
export const WORKER_SOURCE = __SBMLSIM_CORE_WORKER__;

/** The origin of the files of an inline endpoint, which no request leaves the page for. */
const ORIGIN = "https://sbmlsim-core.invalid";

/** The URL of the bundle of an inline endpoint; its files are relative to it. */
const BUNDLE_URL = `${ORIGIN}/bundle/bundle.json`;

/**
 * A factory of the workers of a pool which starts every worker from one `blob:` URL of `source`,
 * as a classic Web Worker.
 */
export function blobWorkers(source = WORKER_SOURCE) {
  let url = null;
  return () => {
    if (typeof globalThis.Worker !== "function") throw new Error("this host has no Web Workers");
    url ??= URL.createObjectURL(new Blob([source], { type: "text/javascript" }));
    return new globalThis.Worker(url);
  };
}

/**
 * The replacer of the JSON of a bundle given as an object, which refuses a seed held as a number
 * which is no safe integer: `JSON.parse` rounded it to a double, which is another seed, and a run
 * of it would draw other values than the service without a word.
 */
function exactSeed(key, value) {
  if (key === "seed" && typeof value === "number" && !Number.isSafeInteger(value)) {
    throw new RangeError(
      `the bundle holds the seed ${value}, which is no integer below 2^53 and lost its digits to ` +
        "JSON.parse: give createInlineEndpoint the bundle as its JSON text",
    );
  }
  return value;
}

/** A response of bytes or of a text. */
function respond(body, status = 200) {
  return new Response(body, { status });
}

/**
 * Creates the panel endpoint of a bundle held in memory, see `createPanelEndpoint` of
 * `panels.mjs`. Options:
 *
 * - `bundle`: the content of `bundle.json`, its JSON text or an object (since 0.81.0 the text,
 *   which the endpoint parses with `parseJson`, so a seed of a run past 2^53 keeps its digits,
 *   which `JSON.parse` of a page rounds to a double; an object holds such a seed as a `BigInt`,
 *   and one whose seed is a number past 2^53 is refused, since its digits are lost);
 * - `files`: the files of the bundle by their path in it (`models/<key>/model.wasm` as bytes,
 *   `models/<key>/model.json` as bytes or text);
 * - `engine`, `mathlib`: the bytes (or `WebAssembly.Module`s) of the runtime;
 * - `workers`: the most workers of the pool (`defaultWorkers()` of `pool.mjs` without);
 * - `createWorker`: creates a worker (`blobWorkers()` without).
 */
export function createInlineEndpoint({ bundle, files = {}, engine, mathlib, workers, createWorker = blobWorkers() }) {
  if (typeof bundle !== "string" && (bundle === null || typeof bundle !== "object")) {
    throw new Error("createInlineEndpoint needs the bundle as its JSON text or an object");
  }
  if (!engine || !mathlib) throw new Error("createInlineEndpoint needs the engine and the math library");
  const text = typeof bundle === "string" ? bundle : stringifyJson(bundle, exactSeed);
  const base = new URL(BUNDLE_URL);
  const load = async (url) => {
    const target = new URL(String(url), base);
    if (target.href === base.href) return respond(text);
    const prefix = new URL("./", base).href;
    if (!target.href.startsWith(prefix)) return respond(`${target.href} is no file of the bundle`, 404);
    const file = files[decodeURIComponent(target.href.slice(prefix.length))];
    if (file === undefined) return respond(`${target.href} is no file of the bundle`, 404);
    return respond(file);
  };
  return createPanelEndpoint({
    bundle: BUNDLE_URL,
    runtime: { engine, mathlib },
    ...(workers === undefined ? {} : { workers }),
    createWorker,
    fetch: load,
  });
}
