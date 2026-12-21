// The routes of the panel service of sbmlsim (`python -m sbmlsim.serve`) answered inside a page:
// `createPanelEndpoint` gives a function with the signature of `fetch` which answers the
// requests of the panels of one model from a bundle (`panelbundle/8`, written by
// `python -m sbmlsim.serve --export`) and runs their simulations on a pool of workers
// (`pool.mjs`), so a panel app is a static page without a server.
//
// Plain ECMAScript without dependencies and without APIs of Node, so it runs in browsers as well:
//
//   import { createPanelEndpoint } from "./panels.mjs";
//   const endpoint = createPanelEndpoint({ bundle: "./glimepiride/bundle.json" });
//   const response = await endpoint("local:glimepiride/api/models/glimepiride/app", {});
//   // the elements of sbmlsim-web: registerEndpoint("local:glimepiride", endpoint)
//
// The bundle is a directory: `bundle.json`, and per model of a run the SBML (`model.xml`) and
// the compiled model (`model.wasm`, `model.json`, written by `sbmlsim-core compile`). Everything
// is loaded on the first request: `bundle.json` and the runtime first, a model at the first
// simulation which needs it.
//
// The routes (the part of the URL from `/api/` on; the model id is the one of the bundle, the
// query `variant` a key of `answers` of the bundle, none the `variant` of the bundle):
//
//   GET  /api/models/{model}/app[?variant=V]               answers[V].app, a 404 for none
//   GET  /api/models/{model}/panels/{panel}[?variant=V]    answers[V].panels[panel].declaration
//   GET  /api/models/{model}/panels/{panel}/data[?variant=V]                         .data
//   POST /api/models/{model}/panels/{panel}/simulate       body { values?, grid?, variant?, draws? }
//   GET  /api/models/{model}/maps/{map}[?variant=V]        answers[V].maps[map].declaration
//   POST /api/models/{model}/maps/{map}/simulate           body { values?, grid?, variant? }
//   GET  /api/models/{model}/figures/{figure}[?variant=V]  answers[V].figures[figure].declaration
//   POST /api/models/{model}/figures/{figure}/simulate     body { values?, variant? }
//   GET  /api/models/{model}/populations/{id}[?variant=V]  answers[V].populations[id].declaration
//   POST /api/models/{model}/populations/{id}/simulate     body { values?, scan, variant? }
//
// A simulation (a POST) runs every simulation of the engine under the deadline of the endpoint
// (`deadlineMs`), or under the one of its header `X-Sbmlsim-Deadline-Ms` (since 0.78.0), a whole
// number of milliseconds from when a worker takes it, 0 for none: a simulation past it is a point
// which failed, as the service answers a point past its `--timeout`.
//
// The points of a knob of `grid` are a count, whose values are the ones `Knob.values` of sbmlsim
// gives (`knobValues`), or (since 0.56.0) the values themselves, each a value of the knob and
// given once, which is how a panel and a map panel run the values of a scan of their page
// (`PageScan` of sbmlsim 0.62), one request for every value.
//
// A map panel (`mappanel/1`) runs as the panel of every selection it reads: its answer is the one
// of a panel, the curve of every curve of the recipe of its run, a row per point of its grid
// (since 0.56.0; one point without), and it runs no draws (a 422). A live figure
// (`livefigure/2`) runs every simulation of its recipes (`runs`, by the key of the simulation) at
// the values of its knobs and answers the curve of every bound element (`elements`, the `x` and
// the `y` of the selection of its binding in the units of its recipe), with the keys of the
// simulations which did not integrate in `status.failed`. It runs one state of its knobs: a grid
// or draws are a 422, as the service answers them.
//
// A recipe carries the `start` of its simulation and its timed `changes`, `[time, target, value]`
// in the units of the model, which set their target in the state before them at their time (the
// changes of one time together, with the doses of that time), since 0.58.0 its `forms`, the changes
// of a formula of the service and of a state of the knobs (`{time, target, constant, terms, at,
// when}`: the value `constant + Σ factor * value(selection)` the engine evaluates from its state
// just before the change, the constant and the factors numbers or trees of the knobs,
// `evaluate`, a change of a number a form without terms, and the change belongs to the state of
// its `at`, every knob of it at its value, every state without, and since 0.64.0 to the states at
// which its condition `when`, a tree of the knobs, is not 0, every state for `null`: a formula of
// the service which is a `piecewise` of the knobs is one form per value under the condition which
// chooses it, e.g. a loading dose, `formApplies`), and its `output`: `grid` without
// changes is the `points + 1` times of the grid, each once (the state after a dose at its time);
// every other run outputs exactly the times sbmlsim simulates (the grid with the times of the
// changes after the start, its `times`, or the steps of the integrator for `steps`), a time of a
// change after the start as two rows, the state before the change and after it, which `x` of the
// recipe lists twice; `x` is `null` for the steps of the integrator, whose times are the ones of
// the integration plus the `x_shift` of the recipe (since 0.59.0, the time shift of the simulation
// in the time unit of the model, no addition for 0), times the `x_factor` of the recipe (1
// without), the factor from the time of the model to the unit of `x`: `(t + x_shift) * x_factor`,
// the order of the service; an `x` of the recipe is written with the shift. A panel or a map panel
// of the steps of the integrator runs one point, a grid is a 422, as the service answers it. The
// times of the changes of every state are the rows of every state: a run of a state without a
// change at such a time outputs it once and that row is its two rows. A curve is its selection
// times its `factor`, and a curve of a `conversion` (since 0.58.0) that times the `factor` of the
// conversion plus its `offset` (`curveValue`), e.g. a living fraction as the percent of dead cells.
//
// A recipe carries `steady_state` (since 0.59.0): `null`, or `{absolute_tolerance,
// relative_tolerance, max_time}` of the steady state every request of the run starts from, which
// the request carries with no pre-initialization of its own (`{preinit: [], ...steady_state}`), so
// the model is equilibrated at the pre-initialization of the request, the condition its knobs set
// included, and a knob of the condition equilibrates again; a condition without a steady state is a
// point which did not integrate.
//
// A recipe of a panel which declares a seed carries it as `seed` (since 0.81.0, an integer of
// `[0, 2^64)`, read from the bundle by `parseJson`, so a seed past 2^53 keeps its digits), which
// the draws of distrib of its model come from. The service runs a panel as a scan of its seed, so
// the point of the flat index `i` of a run sends the seed `child_seed(seed, i)` of sbmlsim-core
// (`childSeed`, the seed itself for the point 0) as the `seed` of its request: the point `i` of a
// grid of a panel or a map panel, the draw `g * draws + d` of the band of the point `g` (the draws
// of a band are a run of their own, the grid by the draws in C order) and the patient `i` of a
// population; a run of one state, a live figure among them, sends the seed itself, which is the
// seed of its point of the experiment. A run of a model which draws (`draws` of its `model.json`)
// without a seed is refused with the 422 of the service, which names the draws and the seed.
//
// A binding of a live figure (`livefigure/2`) has a `simulation` or, with `simulation: null`,
// `points` (keys of runs) and `at`: its element has one point per key, the row of the run whose
// delivered x, `(t + x_shift) * x_factor`, is `at` (the last of two), `null` for a run which did not
// integrate or has no such row. A declaration of a live figure of another contract than
// `livefigure/2`, or of a map panel of another than `mappanel/1`, is refused.
//
// A population panel (`populationpanel/1`, since 0.65.0) runs its virtual patients at one value of
// its scan per request (`scan`, one of `scan.values` of its declaration, compared as doubles), at
// the state of its knobs: the knob of the scan at that value, a knob of `values` at its value and
// every other knob at its default; an optional knob which is `null` or left out is unknown, its
// flag 0 and its value its default, and a knob which is not optional and left out takes its
// default, so both give the same answer and `spec_hash`. The recipe of a population (its `run`) is
// the recipe of a panel run of the population SBML of sbmlsim (`model`, one SBML per population,
// with its own absolute tolerances), whose initial assignments draw every patient from its scores,
// the parameters of the knobs and the flags, plus `known` (the flag parameter of every optional
// knob), `scores` (`{parameters, values}`, a row per patient), `draws` (the curve of every draw),
// `scalars` (`[{id, tree, factor, unit}]` in their order) and `scan` (`{knob, values}`). A patient
// is one request of `simulation/1`: the pre-initialization of the run, the target of every knob at
// `knobValue` and its parameter at its value, the flag of every optional knob and the scores of the
// patient, sorted by id, with the times, changes and forms of the run as a panel run has them. Its
// scalars are `evaluate` of their trees in their order at the scope of the patient: its curves in
// the units of the model at the rows of the run (a time of a change after the start twice, the
// state before the change and after it, which `at` reads the last of), the times of those rows in
// the time of the simulation, the knob state, the flags, the draws (the first row of their curves)
// and the earlier scalars before their factor; a scalar is delivered times its `factor` where it
// is not 1. The answer is `{contract: "populationresult/1", spec_hash, scan, scalars, draws, units,
// provenance, status: {ok, patients, failed}}`: a value which is no finite number is `null`, and a
// patient which does not integrate is `null` in every scalar and draw and its index is in
// `status.failed` (a scalar of a patient which integrated may be `null` where its reduction is
// undefined; such a patient is not failed). A request is checked as the service checks it (a knob
// the population does not declare, the knob of the scan in `values`, a value of the scan which is
// none of its values, `null` of a knob which is not optional, a value outside the bounds of a range
// knob or none of the choices of a choice knob: a 422), and a declaration of another contract, of
// more patients than `MAX_DRAWS` or of more simulations than `MAX_POPULATION_SIMULATIONS` (its
// patients times the values of its scan) is a bundle sbmlsim does not write, a 500, as is a run
// without the flag of an optional knob or with a curve not in the units of the model. One request
// runs at most `MAX_DRAWS` simulations, which wait for the slots of the pool as the points of a
// panel do and are dropped when the request aborts.
//
// The bundle is of the contract `panelbundle/8` since 0.82.0: the uncertainty of a run carries the
// noise of the observations of every curve whose observable has a fitted error model, `noise`
// (`{curve: {kind, a, b, s, group, fit}}`, `a` in the unit of the curve), of which the endpoint
// answers the prediction band next to the band of the draws (above); an endpoint of before would
// drop that band without a word, so it refuses a `/8` bundle as one of another contract, and this
// endpoint refuses a bundle of `/7`.
// `panelbundle/7` (0.81.0): a run of a panel which declares a seed
// carries it, `seed`, which the endpoint draws the seed of every point from (above); an endpoint of
// before would run such a run without its seeds, so it refuses a `/7` bundle as one of another
// contract, and this endpoint refuses a bundle of `/6`.
// `panelbundle/6` (0.78.0): its `variant` names the default
// variant, whose answers a request without a variant gets, and `answers` carries them once, under
// that variant, without the key "". A bundle of `panelbundle/5` carried them twice, under "" and
// under the variant, since its reader looked the answers up by the query alone. An endpoint of
// before refuses a `/6` bundle as one of another contract, and an endpoint refuses a bundle of
// `/5`, which names no variant. A bundle without its `variant`, with a `variant` which is no key
// of `answers` or with answers of the key "" is a bundle sbmlsim does not write, a 500.
// `panelbundle/5` (0.65.0) gave every answer its `populations`, the declarations of
// `populationpanel/1` with their recipes, which an endpoint of `panelbundle/4` would not see.
// `panelbundle/4` (0.64.0) gave a form its condition of the knobs `when` and its constants every
// operation of the knobs (`evaluate`), and its declarations
// are of `panel/2`, which adds the reference bands of a panel; a `panelbundle/3` reader would run
// the forms of one `piecewise` all at once. `panelbundle/3` (0.59.0) added the
// `steady_state` and the `x_shift` of a run, both always. Since `panelbundle/2` (0.58.0) the curves of the runs of a live figure are its
// selections in the units of the model, and `bindings` of a figure carry per bound element the
// formulas of its `x` (`null` for the time of the run), its `y` and its `yerr` (`null` for none), each
// `{tree, factor, unit}`: the tree of the formula over the selections and the knobs, which a page
// evaluates row by row (`evaluate`), the factor into the unit of its axis and that unit, e.g.
// `1 - alive` in % or `BILE_RATE / M_liver` of the FlowRate figures of machine perfusion.
//
// A simulation is checked against the declaration as the service checks it (a knob the panel
// does not declare, a value outside the bounds of a range knob or none of the choices of a
// choice knob, a grid of other points than 1 to the limit of the declaration, a grid over a
// choice knob of other points than its choices: a 422). The knobs of the grid span the product
// of their values in C order (`knobValues`), every other knob takes its value or its default.
// A point is one request of `simulation/1`: the times of the run of the bundle, the
// pre-initialization of the run, of the target of every knob (its value times its factor plus its
// offset, in the units of the model, `knobValue`) and of its parameter (its value, which the
// initial assignments of the derived targets compiled into the model read), sorted by id, the
// selections of the model and its settings with an absolute tolerance per state. A point which
// does not integrate is a row of `null` in every curve and its flat index is in `status.failed`,
// as the service answers it.
//
// A panel whose recipe carries an uncertainty (the sample of the fit of its model, which the
// bundle holds) answers a band next to its curves for the `draws` a request asks for: every
// point of the grid is run once per draw, with the parameters of that draw set before the
// initialization, and `uncertainty.band[curve][point]` is the percentiles of that sample, time
// by time, of the level the recipe states (`low`, `high`; the linear interpolation of the order
// statistics, as numpy and the service compute it). A draw which does not integrate is left out
// of the percentiles and its index is in `uncertainty.failed`. A curve whose observable has a
// fitted error model (`uncertainty.noise[curve]` of the recipe, which the answer repeats) also
// carries the prediction band of its observations, `uncertainty.prediction[curve][point]`
// (`low`, `high`): the quantiles of the same levels of the mixture of the noise of the error
// model over the draws, exact roots of its distribution function (`js/noise.mjs`, the kernel
// `prediction_band` of the service with its bits, on the functions of `mathlib.wasm`); every
// other curve has none, and a recipe without a noise answers empty ones. A run of one point alone carries
// the curves of the draws themselves as `uncertainty.curves[curve]`, where their size is
// bounded; over a grid only the band travels. The draws are the first ones of the sample, which
// is why the sample of a recipe is written in the order of a latin hypercube: a prefix of it is
// a sample of its own, so the band settles as a page asks for more draws instead of jumping.
//
// The runs are shared: the points of one model, end, steady state and pre-initialization are one
// run, so the panels of a page which show one state (each its own curves, all selections of the
// model are simulated) cost one scan; the draws of every point of a grid are a run of their own.
// A run in flight is joined, a finished one is kept in a cache bounded
// by bytes (`MAX_RUN_BYTES`, the least recently used evicted first). A request whose `signal`
// aborts is rejected with its reason, as `fetch` is; a run is dropped when every request which
// waits for it aborted.
//
// Every request the declaration of sbmlsim allows runs (`MAX_GRID` points of `MAX_DRAWS` draws,
// 16384 simulations, a live figure of `MAX_LIVE_SIMULATIONS`, 256): what is bounded is how much
// runs at once. At most `maxInflightRuns` runs simulate at once and the others wait, in order; at
// most `maxQueuedSimulations` simulations of the endpoints of a pool are in its queue (whose
// `maxQueuedJobs`, 1024, refuses one more) and the others wait in the endpoint, in order; and the
// band of a point is read as soon as its draws are back, so a request holds the results of the
// runs which simulate, not of its whole grid.
//
// Every answer is a `Response` with a JSON body; an error is `{"detail": "..."}` with the status
// of the service: 404 (a route, a model or a panel which does not exist, an app which is none),
// 405 (a route of another method), 422 (a request which is refused) and 500 (a bundle or a model
// which does not load, a run which fails otherwise than by an integration). The `detail` is the
// reason; a 500 is also given to `onError` (`console.error` without).
//
// `spec_hash` is the sha256 of the canonical JSON (sorted keys, no whitespace, every character
// which is not ASCII escaped) of the resolved request: the model, the panel, the query `variant`,
// the declaration, the sha256 of the SBML, the value of every knob (its default for one the
// request leaves out), the grid, the draws, the engine and the settings; of a population the value
// of every knob but the knob of the scan (`null` for an unknown optional knob) and the value of the
// scan instead of the grid and the draws. It identifies what was simulated by this endpoint; it is
// not the hash of the service, whose engine and settings differ.

import { childSeed, parseJson, stringifyJson } from "./calls.mjs";
import { EngineError } from "./loader.mjs";
import { checkNoise, createNoiseMath, predictionBand } from "./noise.mjs";
import { DeadlineError, Slots, createPool, defaultWorkers, simulationSlots } from "./pool.mjs";

/** The version of sbmlsim-core (`js/package.json`), which the provenance of a run names. */
export const CORE_VERSION = "0.104.0";

/** The engine a provenance names. */
export const ENGINE = `sbmlsim-core ${CORE_VERSION}`;

/** The contract of a bundle this endpoint reads. */
export const BUNDLE_CONTRACT = "panelbundle/8";

/** The contract of the declaration and of the simulation of a panel. */
export const PANEL_CONTRACT = "panel/2";

/** The contract of the declaration of a population panel (since 0.65.0). */
export const POPULATION_CONTRACT = "populationpanel/1";

/** The contract of the answer of a run of a population panel (since 0.65.0). */
export const POPULATION_RESULT_CONTRACT = "populationresult/1";

/**
 * The most simulations of a population panel, its patients times the values of its scan: the bound
 * of this endpoint itself, `MAX_DRAWS` (256) patients times 16 values of a scan, which sbmlsim
 * never exceeds; a declaration of more is a bundle sbmlsim does not write, a 500. A request runs one value of the scan, at most `MAX_DRAWS` patients.
 */
export const MAX_POPULATION_SIMULATIONS = 4096;

/** The bytes of the values of the runs the cache keeps, 64 MiB as the service. */
export const MAX_RUN_BYTES = 64 * 1024 * 1024;

/** The longest id of a knob or a variant a request names, as the service (`MAX_ID`). */
export const MAX_ID = 128;

/** The most knobs of a panel, the axes one request drives, `MAX_KNOBS` of `sbmlsim.panel`. */
export const MAX_KNOBS = 16;


/**
 * The most draws of an uncertainty a request may ask for, `MAX_DRAWS` of `sbmlsim.panel`, which
 * bounds the sample of a declaration (`max_draws`); a recipe whose sample holds more is refused.
 */
export const MAX_DRAWS = 256;

/** The most points of a grid, `MAX_GRID` of `sbmlsim.panel`. */
export const MAX_GRID = 64;

/** The limits of a request when a declaration has none, the ones of `sbmlsim.panel`. */
export const DEFAULT_LIMITS = Object.freeze({ knobs: MAX_KNOBS, grid: MAX_GRID });

/**
 * The most simulations the endpoints of one pool hand to it at once (`maxQueuedSimulations`),
 * the others wait in the endpoint in the order they were asked for. A band over a grid is
 * `MAX_GRID * MAX_DRAWS` (16384) simulations and a live figure up to `MAX_LIVE_SIMULATIONS` (256)
 * of sbmlsim, so a request of the declaration may need more simulations than the queue of a pool
 * of `createPool` takes (`maxQueuedJobs`, 1024): the endpoint keeps them, not the pool, and never
 * more than this many, or than the `maxQueuedJobs` of its pool, are in the queue of the pool.
 */
export const MAX_QUEUED_SIMULATIONS = 256;

/** The fields of the body of a simulation. */
const REQUEST_FIELDS = new Set(["values", "grid", "variant", "draws"]);

/** The fields of the body of a run of a population panel. */
const POPULATION_FIELDS = new Set(["values", "scan", "variant"]);

/** A request which is answered with an error status. */
class HttpError extends Error {
  constructor(status, detail, headers = {}) {
    super(detail);
    this.status = status;
    this.headers = headers;
  }
}

/**
 * The JSON of a body: `JSON.stringify`, and a seed past 2^53 (a `BigInt`, see `parseJson`) by its
 * digits, which `JSON.stringify` refuses, written by `stringifyJson`, whose replacer the large
 * answers without one do not pay for.
 */
function bodyJson(body) {
  try {
    return JSON.stringify(body);
  } catch (error) {
    if (error instanceof TypeError) return stringifyJson(body);
    throw error;
  }
}

/** A JSON `Response`, a seed past 2^53 (a `BigInt`, see `parseJson`) by its digits. */
function json(status, body, headers = {}) {
  return new Response(bodyJson(body), {
    status,
    headers: { "content-type": "application/json", ...headers },
  });
}

/** A list of ids as the service writes it (Python's `repr` of a list of strings). */
function pyList(ids) {
  return `[${ids.map((id) => `'${id}'`).join(", ")}]`;
}

/**
 * The values of a knob which a grid of `n` points over it runs, as `Knob.values` of sbmlsim: the
 * values of the choices of a choice knob, whatever `n` is; for a range knob `min`, then
 * `(min * (n - 1 - i) + max * i) / (n - 1)` for `i` from 1 to `n - 2`, then `max` (`n` 1 gives
 * `min` alone; `n` defaults to `steps`).
 */
export function knobValues(knob, n = knob.steps) {
  if (knob.kind === "choice") return knob.choices.map((choice) => choice.value);
  if (!Number.isInteger(n) || n < 1) throw new Error(`a grid over the knob '${knob.id}' needs a point, not ${n}`);
  const low = knob.min;
  const high = knob.max;
  if (n === 1) return [low];
  const last = n - 1;
  const inner = [];
  for (let i = 1; i < last; i += 1) inner.push((low * (last - i) + high * i) / last);
  return [low, ...inner, high];
}

/**
 * The canonical JSON of a value: the keys of every object sorted, no whitespace, and every
 * character which is not ASCII escaped as `\uXXXX` (as `json.dumps(value, sort_keys=True,
 * separators=(",", ":"))` of Python escapes it). A field whose value is `undefined` is left out.
 */
export function canonicalJson(value) {
  // a seed past 2^53, a `BigInt` of the bundle (`parseJson`), by its digits
  if (typeof value === "bigint") return value.toString();
  if (value === null || typeof value !== "object") {
    return JSON.stringify(value ?? null).replace(
      /[\u0080-￿]/g,
      (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, "0")}`,
    );
  }
  if (Array.isArray(value)) return `[${value.map((v) => canonicalJson(v)).join(",")}]`;
  const keys = Object.keys(value)
    .filter((key) => value[key] !== undefined)
    .sort();
  return `{${keys.map((key) => `${canonicalJson(key)}:${canonicalJson(value[key])}`).join(",")}}`;
}

const SHA256_K = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);

/** SHA-256 of bytes in plain JavaScript (FIPS 180-4), for a host without `crypto.subtle`. */
function sha256Bytes(bytes) {
  const length = bytes.length;
  const padded = new Uint8Array((((length + 9 + 63) >> 6) << 6));
  padded.set(bytes);
  padded[length] = 0x80;
  const view = new DataView(padded.buffer);
  view.setUint32(padded.length - 8, Math.floor(length / 0x20000000));
  view.setUint32(padded.length - 4, (length << 3) >>> 0);
  const h = new Uint32Array([0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19]);
  const w = new Uint32Array(64);
  const rotr = (x, n) => (x >>> n) | (x << (32 - n));
  for (let offset = 0; offset < padded.length; offset += 64) {
    for (let i = 0; i < 16; i += 1) w[i] = view.getUint32(offset + 4 * i);
    for (let i = 16; i < 64; i += 1) {
      const s0 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >>> 3);
      const s1 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >>> 10);
      w[i] = w[i - 16] + s0 + w[i - 7] + s1;
    }
    let [a, b, c, d, e, f, g, k] = h;
    for (let i = 0; i < 64; i += 1) {
      const t1 = k + (rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)) + ((e & f) ^ (~e & g)) + SHA256_K[i] + w[i];
      const t2 = (rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)) + ((a & b) ^ (a & c) ^ (b & c));
      k = g;
      g = f;
      f = e;
      e = (d + t1) >>> 0;
      d = c;
      c = b;
      b = a;
      a = (t1 + t2) >>> 0;
    }
    h[0] += a;
    h[1] += b;
    h[2] += c;
    h[3] += d;
    h[4] += e;
    h[5] += f;
    h[6] += g;
    h[7] += k;
  }
  const digest = new Uint8Array(32);
  const out = new DataView(digest.buffer);
  h.forEach((word, i) => out.setUint32(4 * i, word));
  return digest;
}

/**
 * The sha256 of a text (encoded as UTF-8) as 64 lower case hexadecimal digits: `crypto.subtle`
 * where the host has it (a browser has it only in a secure context, HTTPS or localhost), else
 * the same digest in plain JavaScript.
 */
export async function sha256Hex(text) {
  const bytes = new TextEncoder().encode(text);
  const digest = globalThis.crypto?.subtle
    ? new Uint8Array(await globalThis.crypto.subtle.digest("SHA-256", bytes))
    : sha256Bytes(bytes);
  return Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** The digest in plain JavaScript, for the tests (`sha256Hex` takes `crypto.subtle` first). */
export function sha256HexFallback(text) {
  return Array.from(sha256Bytes(new TextEncoder().encode(text)), (b) => b.toString(16).padStart(2, "0")).join("");
}

/** The route of a path (the part of a URL from `/api/` on, without its query). */
function route(path) {
  const parts = path.split("/").slice(1).map((part) => decodeURIComponent(part));
  // ["api", "models", model, ...]
  if (parts.length < 4 || parts[0] !== "api" || parts[1] !== "models") return null;
  const model = parts[2];
  if (parts.length === 4 && parts[3] === "app") return { name: "app", method: "GET", model };
  const kinds = { maps: "map", figures: "figure", populations: "population" };
  if (Object.hasOwn(kinds, parts[3]) && (parts.length === 5 || parts.length === 6)) {
    const kind = kinds[parts[3]];
    if (parts.length === 5) return { name: kind, method: "GET", model, panel: parts[4] };
    if (parts[5] === "simulate") return { name: `${kind}Simulate`, method: "POST", model, panel: parts[4] };
    return null;
  }
  if (parts[3] !== "panels" || parts.length < 5) return null;
  const panel = parts[4];
  if (parts.length === 5) return { name: "panel", method: "GET", model, panel };
  if (parts.length === 6 && parts[5] === "data") return { name: "data", method: "GET", model, panel };
  if (parts.length === 6 && parts[5] === "simulate") return { name: "simulate", method: "POST", model, panel };
  return null;
}

/** The method, the URL, the headers, the body and the signal of the arguments of `fetch`. */
async function readInput(input, init) {
  const request = typeof input === "object" && input !== null && typeof input.method === "string" && !(input instanceof URL) ? input : null;
  const url = String(request ? request.url : input);
  const method = String(init.method ?? request?.method ?? "GET").toUpperCase();
  const headers = new Headers(init.headers ?? request?.headers ?? undefined);
  const signal = init.signal ?? request?.signal ?? undefined;
  let body = init.body ?? null;
  if (body === null && request && method !== "GET" && method !== "HEAD") body = await request.text();
  else if (body !== null && typeof body !== "string") body = await new Response(body).text();
  return { url, method, headers, signal, body };
}

/** The request header of the deadline of every simulation of a request, see `deadlineOf`. */
export const DEADLINE_HEADER = "X-Sbmlsim-Deadline-Ms";

/** The most milliseconds of a deadline, the longest delay of `setTimeout`. */
const MAX_DEADLINE_MS = 2147483647;

/**
 * The deadline of the simulations of a request (`DEADLINE_HEADER`): a whole number of
 * milliseconds from 0 (no deadline) to `MAX_DEADLINE_MS`, `fallback` without the header.
 */
function deadlineOf(headers, fallback) {
  const text = headers.get(DEADLINE_HEADER);
  if (text === null) return fallback;
  const value = /^\s*\d{1,10}\s*$/.test(text) ? Number(text) : NaN;
  if (!(value <= MAX_DEADLINE_MS)) {
    throw new HttpError(422, `The header ${DEADLINE_HEADER} '${text}' is no whole number of milliseconds from 0 to ${MAX_DEADLINE_MS}.`);
  }
  return value;
}

/**
 * Reads the body of a simulation as the service reads a `SimulateRequest`: `values` a mapping of
 * knob ids to finite numbers, `grid` a mapping of knob ids to whole numbers of points, at least 1,
 * or to lists of the values themselves, finite numbers, at least one, `variant` a text; ids of at
 * most `MAX_ID` characters, no other field.
 */
function readBody(text) {
  let body;
  try {
    body = text === null || text === "" ? {} : JSON.parse(text);
  } catch {
    throw new HttpError(422, "The body of a simulation is no JSON.");
  }
  if (body === null || typeof body !== "object" || Array.isArray(body)) {
    throw new HttpError(422, "The body of a simulation is no JSON object.");
  }
  const unknown = Object.keys(body).filter((key) => !REQUEST_FIELDS.has(key));
  if (unknown.length > 0) {
    throw new HttpError(422, `The body of a simulation has the unknown fields ${pyList(unknown.sort())}; its fields are ['draws', 'grid', 'values', 'variant'].`);
  }
  const mapping = (name) => {
    const value = body[name] ?? {};
    if (typeof value !== "object" || Array.isArray(value)) throw new HttpError(422, `The field '${name}' is no mapping of knob ids.`);
    for (const id of Object.keys(value)) {
      if (id.length > MAX_ID) throw new HttpError(422, `A knob id of the field '${name}' is longer than ${MAX_ID} characters.`);
    }
    return value;
  };
  const values = mapping("values");
  for (const [id, value] of Object.entries(values)) {
    if (typeof value !== "number" || !Number.isFinite(value)) {
      throw new HttpError(422, `The value of the knob '${id}' is no finite number.`);
    }
  }
  const grid = mapping("grid");
  for (const [id, n] of Object.entries(grid)) {
    if (Array.isArray(n)) {
      if (n.length < 1 || !n.every((value) => typeof value === "number" && Number.isFinite(value))) {
        throw new HttpError(422, `The values of the grid over the knob '${id}' are no list of finite numbers of at least one.`);
      }
      continue;
    }
    if (!Number.isInteger(n) || n < 1) throw new HttpError(422, `The points of the grid over the knob '${id}' are no whole number of at least 1.`);
  }
  const variant = body.variant ?? "";
  if (typeof variant !== "string" || variant.length > MAX_ID) {
    throw new HttpError(422, `The variant is no text of at most ${MAX_ID} characters.`);
  }
  const draws = body.draws ?? 0;
  if (!Number.isInteger(draws) || draws < 0) {
    throw new HttpError(422, `The draws of the uncertainty are no whole number of at least 0.`);
  }
  return { values, grid, variant, draws };
}

/**
 * Reads the body of a run of a population panel as the service reads a `PopulationRequest`:
 * `values` a mapping of at most `MAX_KNOBS` knob ids to finite numbers or `null` (an optional knob
 * which is unknown), `scan` the value of the knob of the scan, a finite number, `variant` a text;
 * ids of at most `MAX_ID` characters, no other field.
 */
function readPopulationBody(text) {
  let body;
  try {
    body = text === null || text === "" ? {} : JSON.parse(text);
  } catch {
    throw new HttpError(422, "The body of a run of a population is no JSON.");
  }
  if (body === null || typeof body !== "object" || Array.isArray(body)) {
    throw new HttpError(422, "The body of a run of a population is no JSON object.");
  }
  const unknown = Object.keys(body).filter((key) => !POPULATION_FIELDS.has(key));
  if (unknown.length > 0) {
    throw new HttpError(422, `The body of a run of a population has the unknown fields ${pyList(unknown.sort())}; its fields are ['scan', 'values', 'variant'].`);
  }
  const values = body.values ?? {};
  if (typeof values !== "object" || Array.isArray(values)) throw new HttpError(422, "The field 'values' is no mapping of knob ids.");
  const ids = Object.keys(values);
  if (ids.length > MAX_KNOBS) throw new HttpError(422, `The field 'values' names ${ids.length} knobs, over the limit of ${MAX_KNOBS}.`);
  for (const id of ids) {
    if (id.length > MAX_ID) throw new HttpError(422, `A knob id of the field 'values' is longer than ${MAX_ID} characters.`);
    const value = values[id];
    if (value !== null && (typeof value !== "number" || !Number.isFinite(value))) {
      throw new HttpError(422, `The value of the knob '${id}' is no finite number or null.`);
    }
  }
  const scan = body.scan;
  if (typeof scan !== "number" || !Number.isFinite(scan)) throw new HttpError(422, "The value of the scan is no finite number.");
  const variant = body.variant ?? "";
  if (typeof variant !== "string" || variant.length > MAX_ID) {
    throw new HttpError(422, `The variant is no text of at most ${MAX_ID} characters.`);
  }
  return { values, scan, variant };
}

/**
 * Checks a request against the limits of its declaration (`limits` of `panel/2`): at most
 * `knobs` values and knobs of the grid, at most `grid` points per knob and in all.
 */
function checkLimits(values, grid, limits) {
  for (const [name, mapping] of [["values", values], ["grid", grid]]) {
    const n = Object.keys(mapping).length;
    if (n > limits.knobs) throw new HttpError(422, `The field '${name}' names ${n} knobs, over the limit of ${limits.knobs}.`);
  }
  let points = 1;
  for (const [id, given] of Object.entries(grid)) {
    const n = Array.isArray(given) ? given.length : given;
    if (n > limits.grid) throw new HttpError(422, `The grid of ${n} points over the knob '${id}' is over the limit of ${limits.grid} points of a request.`);
    points *= n;
  }
  if (points > limits.grid) {
    throw new HttpError(422, `The grid of ${points} points is over the limit of ${limits.grid} points of a request.`);
  }
}

/**
 * Why a value is no value of a knob (`_no_value_of` of sbmlsim): empty for a value within the
 * bounds of a range knob, a stop or not, and for one of the choices of a choice knob.
 */
function noValueOf(knob, value) {
  if (knob.kind === "choice") {
    const choices = knob.choices.map((choice) => choice.value);
    return choices.includes(value) ? "" : `none of the choices [${choices.join(", ")}]`;
  }
  if (knob.min != null && knob.max != null && !(knob.min <= value && value <= knob.max)) {
    return `outside the bounds [${knob.min}, ${knob.max}]`;
  }
  return "";
}

/** Checks the knob ids and the values of a request against the declaration (`check_knobs`, `check_values`). */
function checkKnobs(panelId, knobs, values, grid, run = null) {
  const ids = knobs.map((knob) => knob.id);
  const unknown = [...new Set([...Object.keys(values), ...Object.keys(grid)])].filter((id) => !ids.includes(id)).sort();
  if (unknown.length > 0) {
    throw new HttpError(422, `${pyList(unknown)} are no knobs of the panel '${panelId}', which has ${pyList([...ids].sort())}.`);
  }
  // the service refuses a grid of the steps before it reads a value (`check_knobs` before `check_values`)
  if (run !== null) checkStepsGrid(panelId, run, grid);
  const byId = new Map(knobs.map((knob) => [knob.id, knob]));
  for (const [id, value] of Object.entries(values)) {
    const taken = noValueOf(byId.get(id), value);
    if (taken) throw new HttpError(422, `The value ${value} of the knob '${id}' of the panel '${panelId}' is ${taken}.`);
  }
  for (const [id, n] of Object.entries(grid)) {
    const knob = byId.get(id);
    if (Array.isArray(n)) {
      for (const value of n) {
        const taken = noValueOf(knob, value);
        if (taken) throw new HttpError(422, `The value ${value} of the grid over the knob '${id}' of the panel '${panelId}' is ${taken}.`);
      }
      const twice = [...new Set(n.filter((value, index) => n.indexOf(value) !== index))].sort((a, b) => a - b);
      if (twice.length > 0) {
        throw new HttpError(422, `The grid over the knob '${id}' of the panel '${panelId}' gives the values [${twice.join(", ")}] twice; a grid runs a value once.`);
      }
      continue;
    }
    if (knob.kind === "choice" && n !== knob.choices.length) {
      throw new HttpError(
        422,
        `A grid of ${n} points over the knob '${id}' of the panel '${panelId}' is none it runs: a grid over it runs its ${knob.choices.length} choices.`,
      );
    }
  }
}

/**
 * The state of the knobs of a run of a population at a value of its scan, checked as the service
 * checks it (`population_state` of sbmlsim): an id of no knob, the knob of the scan in `values`, a
 * value of the scan which is none of its values (compared as doubles), `null` of a knob which is
 * not optional and a value its knob does not take are a 422, in this order. The `numbers` are the
 * value of every knob in its unit: the knob of the scan at the value of the scan, a knob of a
 * value its value and every other knob its default, an unknown optional knob (`null` or left out)
 * among them; `known` is the flag of every optional knob, 1 for a knob of a value and 0 else.
 */
function populationState(id, knobs, axis, scanValues, values, scan) {
  const byId = new Map(knobs.map((knob) => [knob.id, knob]));
  const unknown = Object.keys(values).filter((knob) => !byId.has(knob)).sort();
  if (unknown.length > 0) {
    throw new HttpError(422, `${pyList(unknown)} are no knobs of the population panel '${id}', which has ${pyList([...byId.keys()].sort())}.`);
  }
  if (Object.hasOwn(values, axis)) {
    throw new HttpError(422, `The knob '${axis}' of the population panel '${id}' is the knob of its scan, whose value a run takes from the value of the scan.`);
  }
  if (!scanValues.includes(scan)) {
    throw new HttpError(422, `The value ${scan} of the scan of the knob '${axis}' of the population panel '${id}' is none of its values [${scanValues.join(", ")}].`);
  }
  for (const [knob, value] of Object.entries(values)) {
    if (value === null && !byId.get(knob).optional) {
      throw new HttpError(422, `The knob '${knob}' of the population panel '${id}' is not optional, so its value is never unknown (\`null\`).`);
    }
  }
  for (const [knob, value] of Object.entries(values)) {
    if (value === null) continue;
    const taken = noValueOf(byId.get(knob), value);
    if (taken) throw new HttpError(422, `The value ${value} of the knob '${knob}' of the panel '${id}' is ${taken}.`);
  }
  const numbers = {};
  const known = {};
  for (const knob of knobs) {
    const given = Object.hasOwn(values, knob.id) ? values[knob.id] : null;
    const has = given !== null;
    numbers[knob.id] = knob.id === axis ? scan : has ? given : knob.default;
    if (knob.optional) known[knob.id] = has ? 1 : 0;
  }
  return { numbers, known };
}

/** A promise which rejects with the reason of `signal` when it aborts first. */
function abortable(promise, signal) {
  if (!signal) return promise;
  signal.throwIfAborted();
  return new Promise((resolve, reject) => {
    const onAbort = () => reject(signal.reason);
    signal.addEventListener("abort", onAbort, { once: true });
    promise.then(
      (value) => {
        signal.removeEventListener("abort", onAbort);
        resolve(value);
      },
      (error) => {
        signal.removeEventListener("abort", onAbort);
        reject(error);
      },
    );
  });
}

/** The points of a grid in C order (the first axis slowest): one array of values per point. */
function product(axes) {
  let points = [[]];
  for (const axis of axes) {
    const next = [];
    for (const point of points) for (const value of axis.values) next.push([...point, value]);
    points = next;
  }
  return points;
}

/**
 * Whether an error of a simulation is a point which failed, as the service answers it: an error
 * of the engine (an integration which fails, a fact of the model) or a simulation past its
 * deadline (`DeadlineError`), which depends on the load of the machine. A run with a failed point
 * is kept in no cache (`Runs.store`), so the next request of the state runs it again.
 */
function failedPoint(error) {
  return error instanceof EngineError || error instanceof DeadlineError;
}

/**
 * The seed of a run of a recipe (`seed`, since 0.81.0): a `BigInt`, `null` for a run without
 * one. A seed which is no integer of `[0, 2^64)` is a bundle sbmlsim does not write, a 500.
 */
function runSeed(run, id) {
  const seed = run.seed ?? null;
  if (seed === null) return null;
  const valid = typeof seed === "bigint" ? seed >= 0n && seed < 2n ** 64n : Number.isSafeInteger(seed) && seed >= 0;
  if (!valid) throw new Error(`the run of ${id} has the seed ${String(seed)}, not an integer of [0, 2^64)`);
  return BigInt(seed);
}

/**
 * The seed of the point `index` of a run of the seed `seed`, `child_seed(seed, index)` of
 * sbmlsim-core (`childSeed`), the seed itself for the point 0, as the digits a request carries;
 * `null` for a run without a seed. The service runs a panel as a scan of its seed, whose point of
 * the flat index `index` draws from that seed.
 */
function pointSeed(seed, index) {
  return seed === null ? null : childSeed(seed, index).toString();
}

/**
 * Refuses a run of a model which draws (the `draws` of its `model.json`) without a seed, as the
 * service refuses a panel of such a model without one (`SeedError`, a 422): its every simulation
 * draws from the seed, and the engine refuses a request without one.
 */
function checkSeed(info, seed, id) {
  if (seed !== null || info.draws.length === 0) return;
  throw new HttpError(
    422,
    `The panel '${id}' runs a model which draws ${info.draws.join(", ")} of distrib in its initial assignments, ` +
      "which every simulation draws from its seed: the panel declares no seed, give it one, " +
      "`PanelSimulation(seed=...)` or the attribute `seed` of its `simulation`.",
  );
}

/** A request of `simulation/1` with the seed of its point, unchanged for a point without one. */
function seeded(request, seed) {
  return seed === null || seed === undefined ? request : { ...request, seed: BigInt(seed) };
}

/** The runs of the points of a model, shared by the requests of one state (see the module comment). */
class Runs {
  constructor(maxBytes, maxEntries, maxInflight) {
    this.maxEntries = maxEntries;
    this.slots = new Slots(maxInflight);
    this.maxBytes = maxBytes;
    this.bytes = 0;
    this.inflight = new Map();
    this.done = new Map();
  }

  /**
   * The results of the run of `key` (one per point, `null` for a point which failed): a stored
   * one, a run in flight, or a new one of `start(signal)`, whose signal aborts when every
   * request which waits for it aborted or when the run failed. At most `maxInflight` runs
   * simulate at once; a new run beyond them waits for one to finish, in the order they were
   * asked for, and is joined while it waits as one which simulates.
   */
  get(key, start, signal) {
    signal?.throwIfAborted();
    const stored = this.done.get(key);
    if (stored) {
      this.done.delete(key);
      this.done.set(key, stored);
      return Promise.resolve(stored.results);
    }
    let entry = this.inflight.get(key);
    if (!entry) {
      const controller = new AbortController();
      entry = { controller, waiters: 0 };
      entry.promise = this.slots.run(() => start(controller.signal), controller.signal).then(
        (results) => {
          if (this.inflight.get(key) === entry) this.inflight.delete(key);
          this.store(key, results);
          return results;
        },
        (error) => {
          if (this.inflight.get(key) === entry) this.inflight.delete(key);
          controller.abort(error); // the points which still wait in the queue
          throw error;
        },
      );
      entry.promise.catch(() => {}); // a run nobody waits for any more
      this.inflight.set(key, entry);
    }
    entry.waiters += 1;
    if (!signal) return entry.promise;
    return new Promise((resolve, reject) => {
      const onAbort = () => {
        entry.waiters -= 1;
        if (entry.waiters === 0) {
          if (this.inflight.get(key) === entry) this.inflight.delete(key);
          entry.controller.abort(signal.reason);
        }
        reject(signal.reason);
      };
      if (signal.aborted) {
        onAbort();
        return;
      }
      signal.addEventListener("abort", onAbort, { once: true });
      entry.promise.then(
        (results) => {
          signal.removeEventListener("abort", onAbort);
          resolve(results);
        },
        (error) => {
          signal.removeEventListener("abort", onAbort);
          reject(error);
        },
      );
    });
  }

  /** Keeps the results of a run, evicting the least recently used ones beyond the bound. */
  store(key, results) {
    if (results.some((result) => result === null)) return;
    const bytes = 256 + key.length * 2 + results.reduce((sum, result) => sum + 128 + result.values.byteLength + JSON.stringify(result.columns).length * 2, 0);
    if (bytes > this.maxBytes) return;
    const previous = this.done.get(key);
    if (previous) {
      this.bytes -= previous.bytes;
      this.done.delete(key);
    }
    this.done.set(key, { results, bytes });
    this.bytes += bytes;
    for (const [old, entry] of this.done) {
      if (this.bytes <= this.maxBytes && this.done.size <= this.maxEntries) break;
      this.done.delete(old);
      this.bytes -= entry.bytes;
    }
  }
}

/** The most doses of a dosing protocol after its first one, `MAX_DOSES` of sbmlsim. */
export const MAX_DOSES = 1000;

/**
 * The times of the doses of a dosing protocol after its first one, as `dose_times` of
 * `sbmlsim.panel`: `k * interval` for `k = 1, 2, ...` while before the duration (the end without)
 * and the end, at most `MAX_DOSES`; none for an interval which is not positive.
 */
export function doseTimes(interval, duration, end) {
  if (!(interval > 0)) return [];
  const until = duration === null || duration === undefined ? end : Math.min(duration, end);
  const times = [];
  for (let k = 1; k <= MAX_DOSES; k += 1) {
    const time = k * interval;
    if (!(time < until)) break;
    times.push(time);
  }
  return times;
}

/**
 * The changes of the doses of the dosing protocols of a run at a state of its knobs: per dose
 * the increment of its target by the dose of its knob in the unit of the target, in the order of
 * the times (the changes of one time are one change of the engine).
 */
function doseChanges(run, state) {
  const changes = [];
  for (const dosing of run.dosing ?? []) {
    const dose = state[dosing.dose] * run.knobs[dosing.dose].factor;
    const interval = state[dosing.interval] * dosing.interval_factor;
    const duration = dosing.duration === null || dosing.duration === undefined ? null : state[dosing.duration] * dosing.duration_factor;
    for (const time of doseTimes(interval, duration, run.end)) {
      changes.push({ time, values: [], increments: [[dosing.target, dose]] });
    }
  }
  return changes.sort((a, b) => a.time - b.time);
}

/** The contract of the declaration of a map panel. */
export const MAP_CONTRACT = "mappanel/1";

/** The contract of the declaration and the answer of a live figure. */
export const LIVE_CONTRACT = "livefigure/2";

/** The 422 of a grid or of draws of a live figure, which runs one state of its knobs; a map panel runs a grid since 0.56.0. */
export const ONE_STATE = "A live figure runs one state of its knobs, without a grid and without draws.";

/** The 422 of draws of a map panel, which runs a grid (since 0.56.0) and no draws, as the service answers it. */
export const MAP_NO_DRAWS = "A map panel runs no draws of an uncertainty.";

/** The `points + 1` times from `start` to `end`, as `numpy.linspace` computes them. */
export function gridTimes(start, end, points) {
  const step = (end - start) / points;
  const times = Array.from({ length: points + 1 }, (_, k) => k * step + start);
  times[points] = end;
  return times;
}

/** Whether a run has changes: its `changes` (numbers of every state) or its `forms` (since 0.58.0). */
function hasChanges(run) {
  return (run.changes ?? []).length > 0 || (run.forms ?? []).length > 0;
}

/**
 * The times of the changes of a run after its start, of every state of its knobs: the ones of its
 * `changes` and of its `forms`, which the output has twice, the state before the change and after
 * it.
 */
function changeTimes(run) {
  const start = run.start ?? 0;
  const times = new Set();
  for (const [time] of run.changes ?? []) if (time > start) times.add(time);
  for (const form of run.forms ?? []) if (form.time > start) times.add(form.time);
  return times;
}

/** Whether a run outputs its times exactly, every row, rather than once per time of its grid. */
function exactOutput(run) {
  return hasChanges(run) || (run.output ?? "grid") !== "grid";
}

/** The output of the request of a run (`simulation/1`). */
function outputOf(run) {
  const output = run.output ?? "grid";
  if (output === "steps") return "integrator_steps";
  if (output === "times") return { times: [...(run.times ?? [])] };
  if (!hasChanges(run)) return { uniform: { steps: run.points } };
  const times = new Set(gridTimes(run.start ?? 0, run.end, run.points));
  for (const time of changeTimes(run)) times.add(time);
  return { times: [...times].sort((a, b) => a - b) };
}

/**
 * The steady state of the requests of a run (since 0.59.0): `null` for a run from the state of the
 * model, else the `steady_state` of its recipe (`absolute_tolerance`, `relative_tolerance`,
 * `max_time`) without a pre-initialization of its own, so the model is equilibrated in the
 * pre-initialization of the request, the condition of its knobs included.
 */
function steadyStateOf(run) {
  const steadyState = run.steady_state;
  if (steadyState === null) return null;
  if (typeof steadyState !== "object" || Array.isArray(steadyState)) {
    throw new Error(`a run has the steady state ${JSON.stringify(steadyState)}, not null or an object`);
  }
  return { preinit: [], ...steadyState };
}

/**
 * The x of rows of a result of the steps of the integrator: the time of a row plus the `x_shift`
 * of the run, in the time unit of the model, then times its `x_factor` into the unit of `x`, the
 * order of the service (the executor adds the shift, the delivery converts); no addition for no
 * shift, as the executor adds none.
 */
function stepTimes(run, result, rows) {
  const shift = run.x_shift;
  if (typeof shift !== "number") throw new Error(`a run has the shift ${JSON.stringify(shift)}, not a number`);
  const factor = run.x_factor ?? 1;
  const width = result.columns.length;
  return rows.map((r) => {
    const time = result.values[r * width];
    return (shift === 0 ? time : time + shift) * factor;
  });
}

/** The index of the last of the times equal to `at`, -1 where none is (a change at `at` is two rows). */
export function lastRowAt(times, at) {
  return times.lastIndexOf(at);
}

/**
 * Refuses a grid of a run of the steps of the integrator, whose points have times of their own and
 * share no x, with the 422 of the service.
 */
function checkStepsGrid(id, run, grid) {
  const knobs = Object.keys(grid).sort();
  if (knobs.length === 0 || (run.output ?? "grid") !== "steps") return;
  throw new HttpError(
    422,
    `The panel '${id}' outputs the steps of the integrator, whose times differ by the point, so it runs one point and no grid over ${pyList(knobs)}.`,
  );
}

/** The comparisons of a constant of a form, each 1 or 0 (since 0.64.0). */
const COMPARISONS = {
  "<": (a, b) => a < b,
  "<=": (a, b) => a <= b,
  ">": (a, b) => a > b,
  ">=": (a, b) => a >= b,
  "==": (a, b) => a === b,
  "!=": (a, b) => a !== b,
};

/** A number read as a truth value: true when it is not 0, `NaN` included, as numpy reads it. */
function truth(value) {
  return value !== 0;
}

/** The key of a scope inside of a reduction, whose rows a reduction does not reduce again. */
const REDUCING = Symbol("reducing");

/**
 * The value of a tree at a scope, the one evaluator of the trees of a recipe (since 0.65.0): the
 * constants and the conditions of a form at the state of the knobs (`{state}`), a formula of a
 * binding of a live figure at a row of its run (`{state, curves, row}`) and a scalar of a patient
 * of a population (`{state, curves, times, known, draws, scalars}`), the curves of the run of the
 * patient. The scope is `{state, curves?, row?, times?, known?, draws?, scalars?}`, and the nodes
 * are the ones of `scalar_tree` of sbmlsim:
 *
 * - a number as it is; `["knob", id]` the number of the knob in `state`, each the number it carries
 *   in its declared unit, the knob of a scan at its scan value; `["known", id]` the flag of an
 *   optional knob in `known`, 1 or 0; `["draw", name]` and `["scalar", id]` the value of the
 *   patient in `draws` and `scalars`, an earlier scalar before the factor of its output; a leaf
 *   without a value an error;
 * - `["sel", selection]` the value of the curve of the selection at `row`, in the units of the
 *   model, `null` (a gap, a patient whose run failed) `NaN`; a selection without a row is read
 *   outside of a reduction, an error;
 * - the arithmetic `["+", a, b]`, `["-", a, b]`, `["*", a, b]`, `["/", a, b]` and `["neg", a]`, the
 *   power `["^", a, b]` (`numpyPower`), `["fn", name, ...]` a function of numpy of its name
 *   (`TREE_FUNCTIONS`), the comparisons `["<", a, b]`, `["<=", a, b]`, `[">", a, b]`, `[">=", a, b]`,
 *   `["==", a, b]` and `["!=", a, b]` and the logic `["&&", a, b]`, `["||", a, b]` and `["!", a]`,
 *   each 1 or 0, a number read as a truth value true when it is not 0 (`NaN` is), and
 *   `["piecewise", v1, c1, ..., otherwise]`, the first value whose condition is true, else the
 *   last, a value no condition chooses not computed;
 * - the reductions over the rows of `times`, which compute `x` at every row they read with the
 *   values of the patient and do not nest, a scope without `times` an error: `["at", x, t]` the
 *   value at the last row whose time is `t`, the state after a change at `t` which is two rows, a
 *   time which is no output time an error; `["max", x]` and `["min", x]` the extremes over the
 *   rows (of a finite time), ignoring `NaN`, `NaN` when every row is, and a zero extreme +0 (the
 *   extreme plus 0); and
 *   `["loglinear_intercept", x, t0, t1]` and `["loglinear_slope", x, t0, t1]`, the least-squares
 *   line of `log(x)` over the rows of `t0 <= time <= t1` whose value is positive and finite, its
 *   sums taken row after row, `n`, `St = Σ t`, `Sl = Σ l`, `Stt = Σ t*t` and `Stl = Σ t*l` with
 *   `l = log(x)`, then `slope = (n*Stl - St*Sl) / (n*Stt - St*St)` and
 *   `intercept = exp((Sl - slope*St) / n)`, `NaN` with fewer than 3 such rows.
 *
 * The arithmetic, the comparisons, the logic, `piecewise`, `at`, `max` and `min` are the ones of
 * IEEE 754 and give the bits of the service; the power and a function are the ones of `Math`, each
 * call within `FUNCTION_ULPS` units in the last place of numpy's, and the log-linear line, whose
 * closed form cancels, within a relative 1e-12 of the service.
 */
export function evaluate(tree, scope) {
  if (typeof tree === "number") return tree;
  const [operator, a, b] = tree;
  switch (operator) {
    case "knob":
      return leaf(scope.state, tree);
    case "known":
      return leaf(scope.known, tree);
    case "draw":
      return leaf(scope.draws, tree);
    case "scalar":
      return leaf(scope.scalars, tree);
    case "sel": {
      const curve = scope.curves?.[a];
      if (curve === undefined) throw new Error(`a tree reads the selection ${a}, which its run has not`);
      if (typeof scope.row !== "number") throw new Error(`a tree reads the selection ${a} outside of a reduction`);
      const value = curve[scope.row];
      return value === null ? NaN : value;
    }
    case "neg":
      return -evaluate(a, scope);
    case "+":
      return evaluate(a, scope) + evaluate(b, scope);
    case "-":
      return evaluate(a, scope) - evaluate(b, scope);
    case "*":
      return evaluate(a, scope) * evaluate(b, scope);
    case "/":
      return evaluate(a, scope) / evaluate(b, scope);
    case "^":
      return numpyPower(evaluate(a, scope), evaluate(b, scope));
    case "fn": {
      const fn = TREE_FUNCTIONS[a];
      if (!fn) throw new Error(`a tree calls the function ${a}`);
      return fn(...tree.slice(2).map((argument) => evaluate(argument, scope)));
    }
    case "!":
      return truth(evaluate(a, scope)) ? 0 : 1;
    case "&&":
      return truth(evaluate(a, scope)) && truth(evaluate(b, scope)) ? 1 : 0;
    case "||":
      return truth(evaluate(a, scope)) || truth(evaluate(b, scope)) ? 1 : 0;
    case "piecewise": {
      const parts = tree.slice(1);
      if (parts.length % 2 !== 1) throw new Error(`a tree has a piecewise of ${parts.length} parts`);
      for (let k = 0; k + 1 < parts.length; k += 2) {
        if (truth(evaluate(parts[k + 1], scope))) return evaluate(parts[k], scope);
      }
      return evaluate(parts[parts.length - 1], scope);
    }
    case "at":
    case "max":
    case "min":
    case "loglinear_intercept":
    case "loglinear_slope":
      return reduced(tree, scope);
    default: {
      const compare = COMPARISONS[operator];
      if (compare) return compare(evaluate(a, scope), evaluate(b, scope)) ? 1 : 0;
      throw new Error(`a tree has the operator ${operator}`);
    }
  }
}

/** The number of a leaf of a tree in its map of the scope, see `evaluate`. */
function leaf(values, [kind, name]) {
  const number = values?.[name];
  if (typeof number !== "number") throw new Error(`a tree reads the ${kind} ${name}, which has no value`);
  return number;
}

/** The value of a reduction of a tree over the rows of its scope, see `evaluate`. */
function reduced(tree, scope) {
  const [operator, x, t0, t1] = tree;
  if (scope[REDUCING]) throw new Error(`a tree has the reduction ${operator} inside of a reduction`);
  const times = scope.times;
  if (times === undefined) throw new Error(`a tree has the reduction ${operator}, which needs the times of its run`);
  const inner = { ...scope, [REDUCING]: true, row: 0 };
  const at = (row) => {
    inner.row = row;
    return evaluate(x, inner);
  };
  if (operator === "at") {
    const row = lastRowAt(times, t0);
    if (row < 0) throw new Error(`the time ${t0} of at is no output time of the run`);
    return at(row);
  }
  if (operator === "max" || operator === "min") {
    const larger = operator === "max";
    let extreme = NaN;
    for (let row = 0; row < times.length; row += 1) {
      if (!Number.isFinite(times[row])) continue;
      const value = at(row);
      if (Number.isNaN(value)) continue;
      if (Number.isNaN(extreme) || (larger ? value > extreme : value < extreme)) extreme = value;
    }
    return extreme + 0;
  }
  let n = 0;
  let st = 0;
  let sl = 0;
  let stt = 0;
  let stl = 0;
  for (let row = 0; row < times.length; row += 1) {
    const t = times[row];
    if (!(t0 <= t && t <= t1)) continue;
    const value = at(row);
    if (!(Number.isFinite(value) && value > 0)) continue;
    const log = Math.log(value);
    n += 1;
    st += t;
    sl += log;
    stt += t * t;
    stl += t * log;
  }
  if (n < 3) return NaN;
  const slope = (n * stl - st * sl) / (n * stt - st * st);
  return operator === "loglinear_slope" ? slope : Math.exp((sl - slope * st) / n);
}

/**
 * Whether a change of a form belongs to a state of the knobs: every knob of its `at` at its value,
 * and its condition `when` (since 0.64.0) not 0, a form without one of every state.
 */
export function formApplies(form, state) {
  if (!Object.entries(form.at ?? {}).every(([knob, value]) => state[knob] === value)) return false;
  const when = form.when ?? null;
  return when === null || truth(evaluate(when, { state }));
}

/** Whether a form belongs to some states of the knobs only: of an `at` or of a condition `when`. */
function conditionalForm(form) {
  return Object.keys(form.at ?? {}).length > 0 || (form.when ?? null) !== null;
}

/**
 * The changes of a request: the timed changes of the run, the forms of the state of its knobs and
 * the doses at that state, one change per time (the changes of one time together), in the order of
 * their times. A form is a change the engine evaluates from its state just before the change,
 * `constant + Σ factor * value(selection)` (the `forms` of a change of `simulation/1`), a formula
 * of the service which is exactly that sum, or a number of a state of the knobs.
 */
function changesOf(run, state) {
  const byTime = new Map();
  const at = (time) => {
    if (!byTime.has(time)) byTime.set(time, { time, values: [], increments: [] });
    return byTime.get(time);
  };
  for (const [time, target, value] of run.changes ?? []) at(time).values.push([target, value]);
  const scope = { state };
  for (const form of run.forms ?? []) {
    if (!formApplies(form, state)) continue;
    const change = at(form.time);
    change.forms ??= [];
    change.forms.push({
      target: form.target,
      constant: evaluate(form.constant, scope),
      terms: form.terms.map(([selection, factor]) => [selection, evaluate(factor, scope)]),
    });
  }
  for (const change of doseChanges(run, state)) at(change.time).increments.push(...change.increments);
  return [...byTime.values()].sort((a, b) => a.time - b.time);
}

/** The functions of a tree, by the name of numpy, see `evaluate`. */
const TREE_FUNCTIONS = {
  exp: Math.exp,
  log: Math.log,
  log10: Math.log10,
  log2: Math.log2,
  sqrt: Math.sqrt,
  abs: Math.abs,
  sign: (x) => (Number.isNaN(x) ? NaN : x > 0 ? 1 : x < 0 ? -1 : 0),
  sin: Math.sin,
  cos: Math.cos,
  tan: Math.tan,
  sinh: Math.sinh,
  cosh: Math.cosh,
  tanh: Math.tanh,
  arcsin: Math.asin,
  arccos: Math.acos,
  arctan: Math.atan,
  arcsinh: Math.asinh,
  arccosh: Math.acosh,
  arctanh: Math.atanh,
  // as numpy: the second operand unless the first is smaller (larger) or NaN, so NaN propagates
  // and of two equal zeros the second one is the value, `minimum(0, -0)` is -0 and
  // `minimum(-0, 0)` is 0, which `Math.min` does not give
  minimum: (a, b) => (a < b || Number.isNaN(a) ? a : b),
  maximum: (a, b) => (a > b || Number.isNaN(a) ? a : b),
};

/**
 * The power `a ^ b` of a tree, `a ** b` with the values of the `pow` of C at the edges where the
 * `**` of JavaScript differs: `1 ^ b` is 1 and `a ^ 0` is 1 whatever the other is (`NaN`
 * included), and `(-1) ^ ±Infinity` is 1, so it is IEEE `pow` (C99 Annex F) at every edge, e.g.
 * `(-Infinity) ^ 0.5` is `Infinity`, `(-0) ^ 0.5` is 0, `0 ^ -1` is `Infinity` and a negative base
 * to a power which is no integer `NaN`, as the service computes the power of a number and of the
 * values of every patient of a population.
 */
export function numpyPower(a, b) {
  if (a === 1 || b === 0) return 1;
  if (a === -1 && (b === Infinity || b === -Infinity)) return 1;
  return a ** b;
}

/** The relative bound of a function of a tree against numpy: 4 units in the last place. */
export const FUNCTION_ULPS = 4;

/**
 * The values of a formula of a binding of a live figure on its run, row by row: its tree times its
 * `factor` where the factor is not 1, a value which is no finite number `null`, as the service
 * answers it.
 */
export function bindingValues(recipe, curves, state, rows) {
  const out = new Array(rows);
  const scope = { state, curves, row: 0 };
  for (let row = 0; row < rows; row += 1) {
    scope.row = row;
    let value = evaluate(recipe.tree, scope);
    if (recipe.factor !== 1) value *= recipe.factor;
    out[row] = Number.isFinite(value) ? value : null;
  }
  return out;
}

/**
 * The value of a curve of a recipe from a value of its selection: the value times its `factor`,
 * then, for a curve of a linear conversion (since 0.58.0), times the `factor` of the conversion
 * plus its `offset`, the operations of the service, an offset of 0 adding nothing.
 */
export function curveValue(spec, value) {
  const scaled = value * spec.factor;
  const conversion = spec.conversion;
  if (conversion === undefined || conversion === null) return scaled;
  const product = scaled * conversion.factor;
  return conversion.offset === 0 ? product : product + conversion.offset;
}

/**
 * The value a knob sets its target to, in the unit of the target: its value times its `factor`
 * plus its `offset`, which is 0 but for a knob of a temperature in a unit with an offset, e.g. a
 * knob in °C of a temperature the model holds in kelvin (37 °C is 310.15); a knob of a temperature
 * the model holds as the reading on the Celsius scale (`delta_degC`) has the offset 0, as sbmlsim
 * converts it. A knob of the offset 0 sets its value times its factor alone, to the bit. Every
 * knob of a target of a bundle carries its offset; a knob without one, of a bundle of sbmlsim
 * before 0.60.1, is refused: export the bundle again.
 */
export function knobValue(spec, value, id = "") {
  const offset = spec.offset;
  if (typeof offset !== "number") {
    const knob = id === "" ? "the knob" : `the knob ${id}`;
    throw new Error(`${knob} has no offset, a bundle of sbmlsim before 0.60.1: export the bundle again`);
  }
  return offset === 0 ? value * spec.factor : value * spec.factor + offset;
}

/**
 * The pre-initialization of a request of a run at a state of its knobs: the one of the run, the
 * target of every knob at its value in the unit of the target (`knobValue`), and its parameter at
 * its value (the initial assignments of the derived targets read it), sorted by id.
 */
function preinitOf(run, knobs, state, id) {
  const preinit = new Map(run.preinit ?? []);
  for (const knob of knobs) {
    const spec = run.knobs?.[knob.id];
    if (!spec) throw new Error(`the run of ${id} has no knob ${knob.id}`);
    if (spec.target !== null && spec.target !== undefined) preinit.set(spec.target, knobValue(spec, state[knob.id], knob.id));
    if (spec.parameter !== null && spec.parameter !== undefined) preinit.set(spec.parameter, state[knob.id]);
  }
  return [...preinit].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
}

/** The value of every knob of a request of one state: its value, its default without. */
function stateOf(knobs, values) {
  const state = {};
  for (const knob of knobs) state[knob.id] = values[knob.id] ?? knob.default;
  return state;
}

/** The settings of a model of a bundle as the spec hash of an answer names them. */
function hashedSettings(bundleData, key) {
  const entry = bundleData.models[key];
  return { settings: entry.settings, absolute_tolerances: entry.absolute_tolerances ?? {} };
}

/** The provenance of an answer: what ran it, on which model and variant, and how long it took. */
function provenanceOf(bundleData, model, id, run, started) {
  const finished = globalThis.performance?.now() ?? Date.now();
  return {
    model,
    panel: id,
    model_sha256: run?.model_sha256 ?? "",
    variant: run?.variant ?? null,
    engine: ENGINE,
    sbmlsim: bundleData.sbmlsim,
    seconds: (finished - started) / 1000,
    created: new Date().toISOString(),
  };
}

/**
 * The rows of a result of a run which are its output: every row of an exact output (`exactOutput`),
 * and for a run whose forms belong to states of its knobs (since 0.58.0) the rows of every state:
 * a time of a change of another state, which the output of this one has once, is that row twice,
 * the state before and after a change which does not happen, as the service answers it.
 */
function rowsOfRun(run, result) {
  if (!exactOutput(run)) return outputRows(result);
  const every = Array.from({ length: result.nRows }, (_, r) => r);
  const output = outputOf(run);
  const conditional = (run.forms ?? []).some(conditionalForm);
  if (!conditional || output === "integrator_steps") return every;
  const width = result.columns.length;
  const time = (r) => result.values[r * width];
  const doubled = changeTimes(run);
  const rows = [];
  let r = 0;
  for (const t of output.times) {
    if (doubled.has(t) && !(r + 1 < result.nRows && time(r + 1) === t)) {
      rows.push(r, r);
      r += 1;
    } else if (doubled.has(t)) {
      rows.push(r, r + 1);
      r += 2;
    } else {
      rows.push(r);
      r += 1;
    }
  }
  if (r !== result.nRows) throw new Error(`a run outputs ${result.nRows} rows, its times ${r}`);
  return rows;
}

/**
 * The rows of a result which are its output times: of two rows of one time (a change at an
 * output time, the state before it and after it) the one after it.
 */
function outputRows(result) {
  if (result.columns[0] !== "time") throw new Error(`a result has the first column ${result.columns[0]}, not time`);
  const width = result.columns.length;
  const time = (r) => result.values[r * width];
  const rows = [];
  for (let r = 0; r < result.nRows; r += 1) {
    if (r + 1 < result.nRows && time(r + 1) === time(r)) continue;
    rows.push(r);
  }
  return rows;
}

/**
 * The draws of the uncertainty a request gets, 0 for a run without a band.
 *
 * A request which names no number gets no draw: the draws are the work of the band and a
 * request which did not ask for them never pays for them, while the number a client asks for
 * when its host names none is the `draws` of the declaration, which is where a client reads
 * it. A request for more draws than the sample of the recipe holds is refused rather than cut,
 * as a knob outside its bounds is refused: a page which asks for 64 draws and silently gets 32
 * would state a band it did not get. A panel whose recipe carries no uncertainty gets none,
 * whatever it asked for, so a declaration is what decides whether a band exists at all.
 */
function resolveDraws(panel, uncertainty, asked) {
  if (!uncertainty || asked === 0) return 0;
  const max = uncertainty.max_draws ?? (uncertainty.draws ?? []).length;
  if (max > MAX_DRAWS) {
    throw new Error(`the panel ${panel} carries ${max} draws of its uncertainty, more than ${MAX_DRAWS}`);
  }
  if (asked > max) {
    throw new HttpError(422, `The panel '${panel}' carries ${max} draws of its uncertainty, ${asked} were asked for.`);
  }
  return asked;
}

/**
 * The percentile of a sample, the linear interpolation of its order statistics.
 *
 * It is the `linear` method of numpy, which is the one the python half of a panel uses, so the
 * two halves answer the same band. A value which is no finite number is no member of the
 * sample (a draw which did not integrate), and a sample without one has no percentile.
 */
function percentile(sample, share) {
  const sorted = sample.filter((one) => one !== null && one !== undefined && Number.isFinite(one)).sort((a, b) => a - b);
  if (sorted.length === 0) return null;
  const at = share * (sorted.length - 1);
  const low = Math.floor(at);
  const high = Math.ceil(at);
  return sorted[low] + (at - low) * (sorted[high] - sorted[low]);
}

/**
 * Checks the noise of the uncertainty of every panel of a bundle (since `panelbundle/8`, 0.82.0):
 * an object of curves of the panel which are not converted (the noise is of an observable, not
 * of its conversion), each a noise of `checkNoise`. Throws for a bundle sbmlsim does not write,
 * a 500 of every request.
 */
function checkNoises(bundleData) {
  for (const [variant, answers] of Object.entries(bundleData.answers)) {
    for (const [id, entry] of Object.entries(answers?.panels ?? {})) {
      const noise = entry?.run?.uncertainty?.noise;
      if (noise === undefined) continue;
      if (noise === null || typeof noise !== "object" || Array.isArray(noise)) {
        throw new Error(`the noise of the uncertainty of the panel ${id} of the variant '${variant}' is no object`);
      }
      const curveIds = (entry.declaration?.curves ?? []).map((curve) => curve.id);
      for (const [curve, one] of Object.entries(noise)) {
        if (!curveIds.includes(curve)) {
          throw new Error(`the noise of the uncertainty of the panel ${id} names the curve ${curve}, which the panel has not`);
        }
        if ((entry.run.curves?.[curve]?.conversion ?? null) !== null) {
          throw new Error(`the noise of the uncertainty of the panel ${id} is of the curve ${curve}, which converts its values`);
        }
        checkNoise(one);
      }
    }
  }
}

/**
 * Checks the variant of a bundle (since `panelbundle/6`, 0.78.0): the variant whose answers a
 * request without a variant gets, a key of `answers`, which has no key "" of its own. Throws for
 * a bundle sbmlsim does not write, a 500 of every request.
 */
function checkVariant(bundleData) {
  const { answers, variant } = bundleData;
  if (answers === null || typeof answers !== "object" || Array.isArray(answers)) {
    throw new Error("the bundle has no answers");
  }
  if (typeof variant !== "string" || variant === "") {
    throw new Error("the bundle names no variant whose answers a request without a variant gets");
  }
  if (!Object.hasOwn(answers, variant)) {
    throw new Error(`the variant '${variant}' of the bundle has no answers; its variants are ${pyList(Object.keys(answers).sort())}`);
  }
  if (Object.hasOwn(answers, "")) {
    throw new Error(`the bundle has answers of the key "", which a request without a variant gets from its variant '${variant}'`);
  }
}

/**
 * Creates the endpoint of a bundle: a function `(url, init) => Promise<Response>` with the
 * signature of `fetch`, see the module comment. Options:
 *
 * - `bundle`: the URL of `bundle.json` (a string, relative to the page, or a `URL`).
 * - `runtime`: `{ engine, mathlib }`, URLs of `engine.wasm` and `mathlib.wasm` (or their
 *   `WebAssembly.Module`s or bytes); `./runtime/*.wasm` next to this module without.
 * - `workers`: the most workers of the pool (`defaultWorkers()` of `pool.mjs` without).
 * - `createWorker`: creates a worker of the pool (`createPool` of `pool.mjs`).
 * - `pool`: a pool of `createPool` to run on instead of one of its own (e.g. shared by the
 *   endpoints of several bundles), which `close()` leaves open; the endpoint still loads
 *   `runtime.mathlib` for the prediction bands of a run with fitted noise (`noise.mjs`).
 * - `fetch`: loads the files of the bundle and the runtime (`globalThis.fetch` without).
 * - `maxRunBytes`: numeric buffers plus estimated metadata (`MAX_RUN_BYTES` without).
 * - `maxRunEntries`: maximum cached successful runs (128); failed runs are not stored.
 * - `maxInflightRuns`: the most distinct runs which simulate at once (32); a run beyond them waits
 *   in the order it was asked for and is joined while it waits.
 * - `maxQueuedSimulations`: the most simulations the endpoints of the pool hand to it at once
 *   (`MAX_QUEUED_SIMULATIONS` without), the others wait in the endpoint; at most the
 *   `maxQueuedJobs` of the pool.
 * - `deadlineMs`: the deadline of every simulation, in milliseconds from when a worker takes it (the
 *   wait in the queue does not count), 0 for none; the `deadlineMs` of the pool without. A request
 *   sets its own with the header `X-Sbmlsim-Deadline-Ms` (`DEADLINE_HEADER`). A simulation past
 *   its deadline is a point which failed, as the service answers it. A request which joins a run
 *   of another one (the same state, simulating or waiting) gets its points under the deadline of
 *   the request which started the run.
 * - `onError`: called with `{ status, detail, url }` of every answer of a status of 500 or more,
 *   whose body carries the same `detail`; `console.error` of the detail without, `null` for none.
 *
 * The function has `close()`, which terminates the workers of its own pool.
 */
export function createPanelEndpoint(options) {
  const {
    bundle,
    runtime = {
      engine: new URL("./runtime/engine.wasm", import.meta.url),
      mathlib: new URL("./runtime/mathlib.wasm", import.meta.url),
    },
    workers = defaultWorkers(),
    createWorker,
    pool: givenPool = null,
    fetch: load = (url) => globalThis.fetch(url),
    maxRunBytes = MAX_RUN_BYTES,
    maxRunEntries = 128,
    maxInflightRuns = 32,
    maxQueuedSimulations = MAX_QUEUED_SIMULATIONS,
    deadlineMs,
    onError = (failure) => globalThis.console?.error(`sbmlsim-core panel endpoint: ${failure.status} ${failure.detail}`),
  } = options;
  if (onError !== null && typeof onError !== "function") throw new Error("onError must be a function or null");
  if (bundle === undefined || bundle === null) throw new Error("createPanelEndpoint needs the URL of a bundle");
  const bundleUrl = new URL(String(bundle), globalThis.location?.href);
  for (const [name, value] of Object.entries({ maxRunBytes, maxRunEntries, maxInflightRuns, maxQueuedSimulations })) {
    if (!Number.isSafeInteger(value) || value < 1) throw new Error(`${name} must be a positive safe integer`);
  }
  if (deadlineMs !== undefined && !(Number.isInteger(deadlineMs) && deadlineMs >= 0 && deadlineMs <= MAX_DEADLINE_MS)) {
    throw new Error(`deadlineMs must be a whole number from 0 to ${MAX_DEADLINE_MS}`);
  }
  const runs = new Runs(maxRunBytes, maxRunEntries, maxInflightRuns);
  const models = new Map();
  const compiledModels = new Map();
  let loading = null;
  let ownPool = null;
  let closed = false;

  /** The bytes of a file of the bundle or of the runtime. */
  const bytesOf = async (url) => {
    const response = await load(url);
    if (!response.ok) throw new Error(`${url} answers ${response.status}`);
    return new Uint8Array(await response.arrayBuffer());
  };

  /** A runtime module as given (a Module or bytes) or loaded from its URL. */
  const runtimeModule = async (source) =>
    source instanceof WebAssembly.Module || ArrayBuffer.isView(source) || source instanceof ArrayBuffer
      ? source
      : bytesOf(new URL(String(source), globalThis.location?.href));

  /**
   * The functions of `mathlib.wasm` the prediction band of an error model computes with, loaded
   * once (again after a failure) on the thread of the endpoint, when a band first needs them.
   */
  let noiseMath = null;
  const noiseMathOf = () => {
    if (!noiseMath) {
      noiseMath = runtimeModule(runtime.mathlib).then(createNoiseMath);
      noiseMath.catch(() => {
        noiseMath = null;
      });
    }
    return noiseMath;
  };

  /** The bundle and the pool, loaded once (again after a failure). */
  const loaded = () => {
    if (!loading) {
      loading = (async () => {
        const response = await load(bundleUrl);
        if (!response.ok) throw new Error(`${bundleUrl} answers ${response.status}`);
        // a seed past 2^53 is a `BigInt` of its exact value, not the double nearest it
        const data = parseJson(await response.text());
        if (data?.contract !== BUNDLE_CONTRACT) {
          throw new Error(`the bundle is of the contract ${data?.contract}, not ${BUNDLE_CONTRACT}`);
        }
        checkVariant(data);
        checkNoises(data);
        let pool = givenPool;
        if (!pool) {
          const [engine, mathlib] = await Promise.all([runtimeModule(runtime.engine), runtimeModule(runtime.mathlib)]);
          if (closed) throw new Error("the endpoint is closed");
          ownPool = await createPool({ engine, mathlib, workers, ...(createWorker ? { createWorker } : {}) });
          if (closed) ownPool.close();
          pool = ownPool;
        }
        return { bundle: data, pool };
      })();
      loading.catch(() => {
        loading = null;
      });
    }
    return loading;
  };

  /**
   * A compiled model of the bundle (the directory `compiled` of a model entry) in the pool, loaded
   * and added once (again after a failure): its key in the pool and its description. The model
   * keys of a variant name one compiled model (`sbmlsim.serve.export`), so the pool compiles it
   * once and a worker instantiates it once, whichever model key a run names.
   */
  const compiledOf = (pool, compiled) => {
    const dir = new URL(`${String(compiled).replace(/\/+$/, "")}/`, bundleUrl);
    let model = compiledModels.get(dir.href);
    if (!model) {
      model = (async () => {
        const [wasm, text] = await Promise.all([
          bytesOf(new URL("model.wasm", dir)),
          bytesOf(new URL("model.json", dir)).then((bytes) => new TextDecoder().decode(bytes)),
        ]);
        const description = JSON.parse(text);
        const poolKey = dir.href;
        if (!pool.hasModel(poolKey)) {
          // another endpoint on the same pool may have added it meanwhile
          await pool.addModel(poolKey, wasm, text).catch((error) => {
            if (!pool.hasModel(poolKey)) throw error;
          });
        }
        return { poolKey, description };
      })();
      model.catch(() => compiledModels.delete(dir.href));
      compiledModels.set(dir.href, model);
    }
    return model;
  };

  /**
   * A model of the bundle in the pool, loaded once (again after a failure): the key of its
   * compiled model in the pool, its selections and its settings with the absolute tolerance per
   * state in the order of the states of its `model.json`.
   */
  const modelOf = (bundleData, pool, key) => {
    let model = models.get(key);
    if (!model) {
      model = (async () => {
        const entry = bundleData.models?.[key];
        if (!entry) throw new Error(`the bundle has no model ${key}`);
        const { poolKey, description } = await compiledOf(pool, entry.compiled);
        const settings = { ...entry.settings };
        const tolerances = entry.absolute_tolerances ?? {};
        if (Object.keys(tolerances).length > 0) {
          const scalar = settings.absolute_tolerance?.scalar;
          settings.absolute_tolerance = {
            per_state: description.states.map((state) => {
              const value = tolerances[state.id] ?? scalar;
              if (typeof value !== "number") {
                throw new Error(`the model ${key} has no absolute tolerance of its state ${state.id}`);
              }
              return value;
            }),
          };
        }
        return { poolKey, selections: entry.selections, settings, draws: description.draws ?? [] };
      })();
      model.catch(() => models.delete(key));
      models.set(key, model);
    }
    return model;
  };

  /** The answers of the query `variant` of a request, the ones of the variant of the bundle without one. */
  const answersOf = (bundleData, model, variant) => {
    if (variant.length > MAX_ID) throw new HttpError(422, `The variant is no text of at most ${MAX_ID} characters.`);
    const key = variant === "" ? bundleData.variant : variant;
    if (!Object.hasOwn(bundleData.answers, key)) {
      const variants = Object.keys(bundleData.answers).sort();
      throw new HttpError(422, `The model '${model}' has no variant '${variant}'; its variants are ${pyList(variants)}.`);
    }
    return bundleData.answers[key];
  };

  /** The answers of a panel of a query `variant`. */
  const panelOf = (bundleData, model, panel, variant) => {
    const answer = answersOf(bundleData, model, variant).panels?.[panel];
    if (!answer) {
      const within = variant === "" ? "" : ` in its variant '${variant}'`;
      throw new HttpError(404, `'${panel}' is no panel of the model '${model}'${within}.`);
    }
    // a declaration of another contract (`panel/1`, without the reference bands) is a bundle
    // this endpoint does not read, as `partOf` refuses a map panel or a live figure of another
    if (answer.declaration?.contract !== PANEL_CONTRACT) {
      throw new Error(`the panel ${panel} is declared in the contract ${answer.declaration?.contract}, not ${PANEL_CONTRACT}`);
    }
    return answer;
  };

  /**
   * The run of the points of a run of a recipe (`Runs.get`): one request of `simulation/1` per
   * point (`{preinit, changes, seed}`, the seed the digits of the seed of the point or `null`),
   * `null` for a point which does not integrate. An error of the
   * engine is a point which failed, any other error fails the run; the simulations wait for a slot
   * of the pool (`MAX_QUEUED_SIMULATIONS`) in the order of the list.
   */
  const pointsRunner = (pool, info, run, list, jobs) => async (runSignal) => {
    const slots = simulationSlots(pool, maxQueuedSimulations);
    const output = outputOf(run);
    const steadyState = steadyStateOf(run);
    return Promise.all(
      list.map(({ preinit, changes, seed }) =>
        slots.run(() => {
          const request = seeded(
            {
              contract: "simulation/1",
              start: run.start,
              end: run.end,
              output,
              preinit,
              changes,
              steady_state: steadyState,
              selections: info.selections,
              settings: info.settings,
            },
            seed,
          );
          return pool.simulate(info.poolKey, request, { ...jobs, signal: runSignal }).catch((error) => {
            if (failedPoint(error)) return null;
            throw error;
          });
        }, runSignal),
      ),
    );
  };

  /** Runs a simulation of a panel. */
  const simulate = async (bundleData, pool, model, panel, text, signal, jobs) => {
    const started = globalThis.performance?.now() ?? Date.now();
    const { values, grid, variant, draws } = readBody(text);
    const answer = panelOf(bundleData, model, panel, variant);
    const declaration = answer.declaration;
    checkLimits(values, grid, { ...DEFAULT_LIMITS, ...declaration.limits });
    const knobs = declaration.axes ?? [];
    const run = answer.run;
    checkKnobs(panel, knobs, values, grid, run);
    const asked = resolveDraws(panel, run.uncertainty, draws);
    const info = await abortable(modelOf(bundleData, pool, run.model), signal);
    const seed = runSeed(run, `the panel ${panel}`);
    checkSeed(info, seed, panel);

    const axes = knobs
      .filter((knob) => knob.id in grid)
      .map((knob) => ({
        id: knob.id,
        label: knob.label,
        unit: run.knobs?.[knob.id]?.unit ?? null,
        values: Array.isArray(grid[knob.id]) ? [...grid[knob.id]] : knobValues(knob, grid[knob.id]),
      }));
    const fixed = {};
    for (const knob of knobs) if (!(knob.id in grid)) fixed[knob.id] = values[knob.id] ?? knob.default;
    // the point of the flat index `g` of the grid draws from the child seed `g` of the seed
    const points = product(axes).map((point, g) => {
      const state = { ...fixed };
      axes.forEach((axis, i) => {
        state[axis.id] = point[i];
      });
      return {
        preinit: preinitOf(run, knobs, state, `the panel ${panel}`),
        changes: changesOf(run, state),
        seed: pointSeed(seed, g),
      };
    });

    const output = outputOf(run);
    const runner = (list) => pointsRunner(pool, info, run, list, jobs);

    /**
     * The rows of every curve of a list of results, in the order of the list: the row of a
     * result which is null (a run which did not integrate) is null for every time, and its
     * index is one of the failed ones.
     */
    const rowsOf = (list) => {
      const out = {};
      const failedAt = [];
      for (const curve of declaration.curves ?? []) out[curve.id] = [];
      list.forEach((result, index) => {
        if (result === null) failedAt.push(index);
        // a dose at an output time is two rows of that time, the state before it and after it;
        // the curve is the state after it, as the service interpolates onto its times
        const rows = result === null ? [] : rowsOfRun(run, result);
        if (result !== null && run.x !== null && rows.length !== run.x.length) {
          throw new Error(`the run of the panel ${panel} has ${rows.length} rows, its x ${run.x.length}`);
        }
        for (const curve of declaration.curves ?? []) {
          const spec = run.curves?.[curve.id];
          if (!spec) throw new Error(`the run of the panel ${panel} has no curve ${curve.id}`);
          if (result === null) {
            out[curve.id].push((run.x ?? []).map(() => null));
            continue;
          }
          const width = result.columns.length;
          const column = result.columns.indexOf(spec.selection);
          if (column < 0) throw new Error(`the model ${run.model} does not select ${spec.selection}`);
          const row = new Array(rows.length);
          rows.forEach((r, i) => {
            const value = curveValue(spec, result.values[r * width + column]);
            row[i] = Number.isFinite(value) ? value : null;
          });
          out[curve.id].push(row);
        }
      });
      return { curves: out, failed: failedAt };
    };

    const runKey = JSON.stringify([run.model, run.start, run.end, run.points, output, run.steady_state, points]);
    const results = await runs.get(runKey, runner(points), signal);
    const { curves, failed } = rowsOf(results);
    // the x of the steps of the integrator is the one of its run, a panel of them runs one point
    // (`checkStepsGrid`), and none for a run which did not integrate
    const integrated = results.find((result) => result !== null);
    const x = run.x ?? (integrated === undefined ? [] : stepTimes(run, integrated, rowsOfRun(run, integrated)));

    /**
     * The uncertainty of the answer: the band of every curve for every point of the grid, and
     * the curves of the draws themselves for a run of one point, where their size is bounded.
     *
     * Every draw is the run of its point with the parameters of its vector of the sample set
     * before the initialization, exactly as a knob with a `parameter` is set, and the draws of
     * a point are its own sample: the band is the percentiles of that sample, time by time.
     *
     * The draws of every point are a run of their own, which the requests of that point share,
     * and the band of a point is read as soon as its draws are back, so what a request holds is
     * the draws of the points which are simulated and not of the whole grid: a band over a grid
     * of `MAX_GRID` points of `MAX_DRAWS` draws each is 16384 simulations, which wait for the
     * runs (`maxInflightRuns`) and the slots of the pool (`maxQueuedSimulations`) in order.
     */
    const uncertaintyOf = async () => {
      if (asked === 0) return null;
      const vectors = (run.uncertainty.draws ?? []).slice(0, asked);
      const parameters = run.uncertainty.parameters ?? [];
      const level = run.uncertainty.level ?? 0.9;
      const low = (1 - level) / 2;
      const high = (1 + level) / 2;
      const curveIds = (declaration.curves ?? []).map((curve) => curve.id);
      // the noise of the observations of the curves with a fitted error model, see `js/noise.mjs`,
      // checked when the bundle is read (`checkNoises`)
      const noise = run.uncertainty.noise ?? {};
      const math = Object.keys(noise).length > 0 ? await noiseMathOf() : null;
      const ofPoint = async (point, g) => {
        // the draws of a band are a run of their own, the grid by the draws in C order: the draw
        // `d` of the point `g` draws from the child seed `g * draws + d` of the seed
        const drawPoints = vectors.map((vector, d) => {
          const preinit = new Map(point.preinit);
          parameters.forEach((id, k) => preinit.set(id, vector[k]));
          return {
            preinit: [...preinit].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)),
            changes: point.changes,
            seed: pointSeed(seed, g * asked + d),
          };
        });
        const drawKey = JSON.stringify([run.model, run.start, run.end, run.points, output, run.steady_state, drawPoints]);
        const drawn = rowsOf(await runs.get(drawKey, runner(drawPoints), signal));
        const band = {};
        for (const id of curveIds) {
          const sample = drawn.curves[id];
          const ends = { low: new Array(run.x.length), high: new Array(run.x.length) };
          for (let t = 0; t < run.x.length; t += 1) {
            const column = sample.map((row) => row[t]);
            ends.low[t] = percentile(column, low);
            ends.high[t] = percentile(column, high);
          }
          band[id] = ends;
        }
        const prediction = {};
        for (const id of Object.keys(noise)) {
          // the roots of a prediction band take a while on the thread of the page (about 0.1 s
          // for 256 draws of 500 times): yield to it before every curve of every point
          await new Promise((resolve) => setTimeout(resolve, 0));
          const [lower, upper] = predictionBand(noise[id], drawn.curves[id], [low, high], math);
          prediction[id] = { low: lower, high: upper };
        }
        return { band, prediction, failed: drawn.failed, curves: points.length === 1 ? drawn.curves : null };
      };
      const perPoint = await Promise.all(points.map(ofPoint));
      const band = {};
      for (const id of curveIds) band[id] = perPoint.map((one) => one.band[id]);
      const prediction = {};
      for (const id of Object.keys(noise)) prediction[id] = perPoint.map((one) => one.prediction[id]);
      return {
        draws: asked,
        fit: run.uncertainty.fit ?? "",
        level,
        band,
        noise,
        prediction,
        ...(points.length === 1 ? { curves: perPoint[0].curves } : {}),
        // the index of a failed draw in the draws of every point one after another
        failed: perPoint.flatMap((one, p) => one.failed.map((d) => p * asked + d)),
      };
    };
    const uncertainty = await uncertaintyOf();

    const resolvedValues = {};
    for (const knob of knobs) if (!(knob.id in grid)) resolvedValues[knob.id] = fixed[knob.id];
    const resolvedGrid = {};
    for (const knob of knobs) if (knob.id in grid) resolvedGrid[knob.id] = grid[knob.id];
    const specHash = await sha256Hex(
      canonicalJson({
        contract: PANEL_CONTRACT,
        model,
        panel,
        variant,
        declaration,
        model_sha256: run.model_sha256,
        values: resolvedValues,
        grid: resolvedGrid,
        draws: asked,
        engine: ENGINE,
        settings: hashedSettings(bundleData, run.model),
      }),
    );
    return {
      contract: PANEL_CONTRACT,
      spec_hash: specHash,
      x,
      dims: axes,
      curves,
      units: run.units,
      provenance: provenanceOf(bundleData, model, panel, run, started),
      status: { ok: failed.length === 0, points: results.length, failed },
      ...(uncertainty === null ? {} : { uncertainty }),
    };
  };

  /** The answers of a map panel or a live figure of a query `variant`. */
  const partOf = (bundleData, model, kind, id, variant) => {
    const answer = answersOf(bundleData, model, variant)[kind === "map" ? "maps" : "figures"]?.[id];
    if (!answer) {
      const within = variant === "" ? "" : ` in its variant '${variant}'`;
      const what = kind === "map" ? "map panel" : "live figure";
      throw new HttpError(404, `'${id}' is no ${what} of the model '${model}'${within}.`);
    }
    // a declaration of another contract (a live figure of `livefigure/1`, before the curve of
    // points) is a bundle this endpoint does not read
    const contract = kind === "map" ? MAP_CONTRACT : LIVE_CONTRACT;
    if (answer.declaration?.contract !== contract) {
      throw new Error(`the ${kind} ${id} is declared in the contract ${answer.declaration?.contract}, not ${contract}`);
    }
    return answer;
  };

  /**
   * Runs one state of the knobs of a recipe: its pre-initialization, the target and the
   * parameter of every knob at its value, its timed changes and its doses, one request of
   * `simulation/1` of the seed of the point `index` of the run (the seed itself for 0, see
   * `pointSeed`); `null` for a run which does not integrate.
   */
  const runState = async (bundleData, pool, id, run, knobs, values, signal, jobs, index = 0) => {
    const info = await abortable(modelOf(bundleData, pool, run.model), signal);
    const seed = runSeed(run, id);
    checkSeed(info, seed, id);
    const state = stateOf(knobs, values);
    const point = { preinit: preinitOf(run, knobs, state, id), changes: changesOf(run, state), seed: pointSeed(seed, index) };
    const key = JSON.stringify([run.model, run.start ?? 0, run.end, run.points, outputOf(run), run.steady_state, [point]]);
    const slots = simulationSlots(pool, maxQueuedSimulations);
    const [result] = await runs.get(
      key,
      (runSignal) =>
        slots
          .run(
            () =>
              pool.simulate(
                info.poolKey,
                seeded(
                  {
                    contract: "simulation/1",
                    start: run.start ?? 0,
                    end: run.end,
                    output: outputOf(run),
                    preinit: point.preinit,
                    changes: point.changes,
                    steady_state: steadyStateOf(run),
                    selections: info.selections,
                    settings: info.settings,
                  },
                  point.seed,
                ),
                { ...jobs, signal: runSignal },
              ),
            runSignal,
          )
          .then(
            (one) => [one],
            (error) => {
              if (failedPoint(error)) return [null];
              throw error;
            },
          ),
      signal,
    );
    return result;
  };

  /**
   * The times and the values of the curves of a run of a recipe: the rows of its output, the `x`
   * of the recipe or, for the steps of the integrator, the times of the result in the unit of
   * `x`, and every curve times its factor, a value which is no finite number `null`; the values
   * of a run which did not integrate are `null` at every time of the recipe.
   */
  const curvesOfRun = (id, run, result, ids) => {
    const curves = {};
    if (result === null) {
      for (const curve of ids) curves[curve] = (run.x ?? []).map(() => null);
      return { x: run.x ?? [], curves };
    }
    if (result.columns[0] !== "time") throw new Error(`a result has the first column ${result.columns[0]}, not time`);
    const width = result.columns.length;
    const rows = rowsOfRun(run, result);
    if (run.x !== null && run.x !== undefined && rows.length !== run.x.length) {
      throw new Error(`the run of ${id} has ${rows.length} rows, its x ${run.x.length}`);
    }
    const x = run.x ?? stepTimes(run, result, rows);
    for (const curve of ids) {
      const spec = run.curves?.[curve];
      if (!spec) throw new Error(`the run of ${id} has no curve ${curve}`);
      const column = result.columns.indexOf(spec.selection);
      if (column < 0) throw new Error(`the model ${run.model} does not select ${spec.selection}`);
      curves[curve] = rows.map((r) => {
        const value = curveValue(spec, result.values[r * width + column]);
        return Number.isFinite(value) ? value : null;
      });
    }
    return { x, curves };
  };

  /** Reads the body of a run of a map panel or a live figure: values and a variant, no grid or draws. */
  const readState = (text, declaration, id) => {
    const { values, grid, variant, draws } = readBody(text);
    if (Object.keys(grid).length > 0 || draws > 0) throw new HttpError(422, ONE_STATE);
    checkLimits(values, {}, { ...DEFAULT_LIMITS, ...declaration?.limits });
    return { values, variant };
  };

  /**
   * Runs a map panel: the answer of a panel of every curve of its recipe, of one point or of a
   * grid of its knobs (since 0.56.0, the values of a scan of its page in one request), a row per
   * point in C order as a panel answers it; every point is a run of one state, which the requests
   * of that state share.
   */
  const simulateMap = async (bundleData, pool, model, id, text, signal, jobs) => {
    const started = globalThis.performance?.now() ?? Date.now();
    const { values, grid, variant, draws } = readBody(text);
    const answer = partOf(bundleData, model, "map", id, variant);
    if (draws > 0) throw new HttpError(422, MAP_NO_DRAWS);
    checkLimits(values, grid, { ...DEFAULT_LIMITS, ...answer.declaration?.limits });
    const knobs = answer.declaration.axes ?? [];
    const run = answer.run;
    checkKnobs(id, knobs, values, grid, run);
    const axes = knobs
      .filter((knob) => knob.id in grid)
      .map((knob) => ({
        id: knob.id,
        label: knob.label,
        unit: run.knobs?.[knob.id]?.unit ?? null,
        values: Array.isArray(grid[knob.id]) ? [...grid[knob.id]] : knobValues(knob, grid[knob.id]),
      }));
    const fixed = {};
    for (const knob of knobs) if (!(knob.id in grid)) fixed[knob.id] = values[knob.id] ?? knob.default;
    const states = product(axes).map((point) => {
      const state = { ...fixed };
      axes.forEach((axis, i) => {
        state[axis.id] = point[i];
      });
      return state;
    });
    // the point of the flat index `g` of the grid draws from the child seed `g` of the seed
    const results = await Promise.all(states.map((state, g) => runState(bundleData, pool, id, run, knobs, state, signal, jobs, g)));
    const ids = Object.keys(run.curves ?? {});
    const runsOf = results.map((result) => curvesOfRun(id, run, result, ids));
    const failed = results.flatMap((result, index) => (result === null ? [index] : []));
    const resolved = stateOf(
      knobs.filter((knob) => !(knob.id in grid)),
      fixed,
    );
    const resolvedGrid = {};
    for (const knob of knobs) if (knob.id in grid) resolvedGrid[knob.id] = grid[knob.id];
    const specHash = await sha256Hex(
      canonicalJson({
        contract: MAP_CONTRACT,
        model,
        panel: id,
        variant,
        declaration: answer.declaration,
        model_sha256: run.model_sha256,
        values: resolved,
        // a run of one state hashes as it did before a map took a grid
        ...(axes.length > 0 ? { grid: resolvedGrid } : {}),
        engine: ENGINE,
        settings: hashedSettings(bundleData, run.model),
      }),
    );
    return {
      contract: PANEL_CONTRACT,
      spec_hash: specHash,
      x: runsOf[0]?.x ?? [],
      dims: axes,
      curves: Object.fromEntries(ids.map((curve) => [curve, runsOf.map((one) => one.curves[curve])])),
      units: run.units,
      provenance: provenanceOf(bundleData, model, id, run, started),
      status: { ok: failed.length === 0, points: states.length, failed },
    };
  };

  /**
   * The element of a curve of one point per simulation: for every key of `points` the row of its
   * run whose delivered x (its time plus the shift, times the factor of its `x`, `read[key].x`) is
   * the `at` of the binding, the last of two, as the service compares the x it delivers, read with
   * the formulas of its `x` and `y`; a run which did not integrate or has no row of that time gives
   * `null`.
   */
  const pointsElement = (id, answer, binding, keys, results, read, state) => {
    const recipe = answer.bindings?.[binding.element];
    if (!recipe) throw new Error(`the live figure ${id} has no formulas of the element ${binding.element}`);
    const x = [];
    const y = [];
    for (const key of binding.points) {
      const k = keys.indexOf(key);
      if (k < 0 || !answer.runs[key]) throw new Error(`the live figure ${id} has no run ${key}`);
      const at = results[k] === null ? -1 : lastRowAt(read[key].x, binding.at);
      if (at < 0) {
        x.push(null);
        y.push(null);
        continue;
      }
      const one = Object.fromEntries(Object.entries(read[key].curves).map(([curve, values]) => [curve, [values[at]]]));
      x.push(bindingValues(recipe.x, one, state, 1)[0]);
      y.push(bindingValues(recipe.y, one, state, 1)[0]);
    }
    return { simulation: null, points: binding.points, x, y, x_unit: recipe.x.unit ?? null, unit: recipe.y.unit ?? null };
  };

  /** Runs the simulations of a live figure: the curve of every bound element. */
  const simulateFigure = async (bundleData, pool, model, id, text, signal, jobs) => {
    const started = globalThis.performance?.now() ?? Date.now();
    const { variant } = readBody(text);
    const answer = partOf(bundleData, model, "figure", id, variant);
    const { values } = readState(text, answer.declaration, id);
    const declaration = answer.declaration;
    const knobs = declaration.axes ?? [];
    checkKnobs(id, knobs, values, {});
    const keys = Object.keys(answer.runs ?? {});
    const bindings = declaration.bindings ?? [];
    const results = await Promise.all(
      keys.map((key) => runState(bundleData, pool, `${id}/${key}`, answer.runs[key], knobs, values, signal, jobs)),
    );
    const read = {};
    keys.forEach((key, k) => {
      const run = answer.runs[key];
      read[key] = curvesOfRun(`${id}[${key}]`, run, results[k], Object.keys(run.curves ?? {}));
    });
    const state = stateOf(knobs, values);
    const elements = {};
    for (const binding of bindings) {
      if (binding.simulation === null) {
        elements[binding.element] = pointsElement(id, answer, binding, keys, results, read, state);
        continue;
      }
      const run = answer.runs[binding.simulation];
      if (!run) throw new Error(`the live figure ${id} has no run ${binding.simulation}`);
      const recipe = answer.bindings?.[binding.element];
      if (!recipe) throw new Error(`the live figure ${id} has no formulas of the element ${binding.element}`);
      const { x, curves } = read[binding.simulation];
      const rows = x.length;
      const element = {
        simulation: binding.simulation,
        x: recipe.x === null ? x : bindingValues(recipe.x, curves, state, rows),
        y: bindingValues(recipe.y, curves, state, rows),
        x_unit: recipe.x === null ? (run.units?.x ?? null) : (recipe.x.unit ?? null),
        unit: recipe.y.unit ?? null,
      };
      if (recipe.yerr !== null && recipe.yerr !== undefined) element.yerr = bindingValues(recipe.yerr, curves, state, rows);
      elements[binding.element] = element;
    }
    const failed = keys.filter((_, k) => results[k] === null);
    const resolved = stateOf(knobs, values);
    const first = answer.runs[keys[0]];
    const specHash = await sha256Hex(
      canonicalJson({
        contract: LIVE_CONTRACT,
        model,
        figure: id,
        variant,
        declaration: { bindings, simulations: declaration.simulations, axes: knobs },
        model_sha256: Object.fromEntries(keys.map((key) => [key, answer.runs[key].model_sha256])),
        values: resolved,
        engine: ENGINE,
        settings: Object.fromEntries(
          [...new Set(keys.map((key) => answer.runs[key].model))].map((key) => [key, hashedSettings(bundleData, key)]),
        ),
      }),
    );
    return {
      contract: LIVE_CONTRACT,
      spec_hash: specHash,
      elements,
      provenance: provenanceOf(bundleData, model, id, first, started),
      status: { ok: failed.length === 0, simulations: keys.length, failed },
    };
  };

  /**
   * The answers of a population panel of a query `variant`: a declaration of another contract
   * than `populationpanel/1`, of more patients than `MAX_DRAWS` or of more simulations than
   * `MAX_POPULATION_SIMULATIONS`, or a run whose scores are not one row per patient, is a bundle
   * which sbmlsim does not write, a 500.
   */
  const populationOf = (bundleData, model, id, variant) => {
    const answer = answersOf(bundleData, model, variant).populations?.[id];
    if (!answer) {
      const within = variant === "" ? "" : ` in its variant '${variant}'`;
      throw new HttpError(404, `'${id}' is no population panel of the model '${model}'${within}.`);
    }
    const declaration = answer.declaration;
    if (declaration?.contract !== POPULATION_CONTRACT) {
      throw new Error(`the population ${id} is declared in the contract ${declaration?.contract}, not ${POPULATION_CONTRACT}`);
    }
    const n = declaration.population?.n;
    const k = (declaration.scan?.values ?? []).length;
    if (!Number.isSafeInteger(n) || n < 1 || n > MAX_DRAWS) {
      throw new Error(`the population ${id} declares ${n} patients, not 1 to ${MAX_DRAWS}`);
    }
    if (n * k > MAX_POPULATION_SIMULATIONS) {
      throw new Error(`the population ${id} declares ${n} patients over ${k} values of its scan, ${n * k} simulations, more than ${MAX_POPULATION_SIMULATIONS}`);
    }
    const rows = answer.run?.scores?.values?.length;
    if (rows !== n) throw new Error(`the run of the population ${id} carries ${rows} rows of scores, not the ${n} patients of its declaration`);
    return answer;
  };

  /**
   * Runs the patients of a population panel at one value of its scan (see the module comment):
   * one request of `simulation/1` per patient, the scalars of every patient evaluated from its
   * curves (`evaluate`) in their order and delivered times their factor, and the draws at the
   * first row; a patient which does not integrate is `null` in every scalar and draw and its index
   * is in `status.failed`.
   */
  const simulatePopulation = async (bundleData, pool, model, id, text, signal, jobs) => {
    const started = globalThis.performance?.now() ?? Date.now();
    const { values, scan, variant } = readPopulationBody(text);
    const answer = populationOf(bundleData, model, id, variant);
    const { declaration, run } = answer;
    const knobs = declaration.axes ?? [];
    const axis = declaration.scan.knob;
    const { numbers, known } = populationState(id, knobs, axis, declaration.scan.values, values, scan);
    if ((run.output ?? "grid") !== "times" || !Array.isArray(run.times)) {
      throw new Error(`the run of the population ${id} outputs ${JSON.stringify(run.output)}, not its times`);
    }
    const info = await abortable(modelOf(bundleData, pool, run.model), signal);

    // the pre-initialization of every patient: the one of the run, the targets and parameters of
    // the knobs, the flags of the optional knobs and the scores of the patient, sorted by id
    const base = new Map(preinitOf(run, knobs, numbers, `the population ${id}`));
    const flags = run.known ?? {};
    for (const knob of Object.keys(known)) {
      if (!Object.hasOwn(flags, knob)) throw new Error(`the run of the population ${id} has no flag of its optional knob ${knob}`);
    }
    for (const [knob, parameter] of Object.entries(flags)) {
      if (typeof known[knob] !== "number") throw new Error(`the run of the population ${id} flags ${knob}, which is no optional knob`);
      base.set(parameter, known[knob]);
    }
    const parameters = run.scores.parameters;
    const changes = changesOf(run, numbers);
    const seed = runSeed(run, `the population ${id}`);
    checkSeed(info, seed, id);
    // the patient `i` draws from the child seed `i` of the seed
    const points = run.scores.values.map((row, i) => {
      if (row.length !== parameters.length) throw new Error(`the run of the population ${id} has a row of ${row.length} scores, not ${parameters.length}`);
      const preinit = new Map(base);
      parameters.forEach((parameter, k) => preinit.set(parameter, row[k]));
      return { preinit: [...preinit].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)), changes, seed: pointSeed(seed, i) };
    });
    const runKey = JSON.stringify([run.model, run.start, run.end, run.points, outputOf(run), run.steady_state, points]);
    const results = await runs.get(runKey, pointsRunner(pool, info, run, points, jobs), signal);

    // the times of the rows the scalars read, in the time of the simulation: a time of a change
    // after the start twice, the state before the change and after it
    const doubled = changeTimes(run);
    const times = run.times.flatMap((time) => (doubled.has(time) ? [time, time] : [time]));
    const n = points.length;
    const finite = (value) => (Number.isFinite(value) ? value : null);
    const scalars = Object.fromEntries(run.scalars.map((spec) => [spec.id, new Array(n).fill(null)]));
    const draws = Object.fromEntries(Object.keys(run.draws).map((name) => [name, new Array(n).fill(null)]));
    const failed = [];
    results.forEach((result, patient) => {
      if (result === null) {
        failed.push(patient);
        return;
      }
      const rows = rowsOfRun(run, result);
      if (rows.length !== times.length) throw new Error(`the run of the population ${id} has ${rows.length} rows, its times ${times.length}`);
      const width = result.columns.length;
      const curves = {};
      // the curves of a population are its selections in the units of the model
      for (const [curve, spec] of Object.entries(run.curves ?? {})) {
        if (spec.factor !== 1 || (spec.conversion ?? null) !== null) {
          throw new Error(`the curve ${curve} of the population ${id} is converted, not in the units of the model`);
        }
        const column = result.columns.indexOf(spec.selection);
        if (column < 0) throw new Error(`the model ${run.model} does not select ${spec.selection}`);
        curves[curve] = rows.map((r) => result.values[r * width + column]);
      }
      const drawn = {};
      for (const [name, curve] of Object.entries(run.draws)) {
        if (!curves[curve]) throw new Error(`the run of the population ${id} has no curve ${curve} of the draw ${name}`);
        drawn[name] = curves[curve][0];
        draws[name][patient] = finite(drawn[name]);
      }
      // an earlier scalar is read in its derived unit, before the factor of its output
      const derived = {};
      const scope = { state: numbers, curves, times, known, draws: drawn, scalars: derived };
      for (const spec of run.scalars) {
        const value = evaluate(spec.tree, scope);
        derived[spec.id] = value;
        scalars[spec.id][patient] = finite(spec.factor !== 1 ? value * spec.factor : value);
      }
    });

    const resolved = {};
    for (const knob of knobs) {
      if (knob.id === axis) continue;
      if (Object.hasOwn(values, knob.id)) resolved[knob.id] = values[knob.id];
      else resolved[knob.id] = knob.optional ? null : knob.default;
    }
    const specHash = await sha256Hex(
      canonicalJson({
        contract: POPULATION_RESULT_CONTRACT,
        model,
        population: id,
        variant,
        declaration,
        model_sha256: run.model_sha256,
        values: resolved,
        scan,
        engine: ENGINE,
        settings: hashedSettings(bundleData, run.model),
      }),
    );
    return {
      contract: POPULATION_RESULT_CONTRACT,
      spec_hash: specHash,
      scan,
      scalars,
      draws,
      units: Object.fromEntries(run.scalars.map((spec) => [spec.id, spec.unit ?? null])),
      provenance: provenanceOf(bundleData, model, id, run, started),
      status: { ok: failed.length === 0, patients: n, failed },
    };
  };

  async function endpoint(input, init = {}) {
    const { url, method, headers, signal, body } = await readInput(input, init ?? {});
    signal?.throwIfAborted();
    try {
      const at = url.indexOf("/api/");
      const [path, query = ""] = (at < 0 ? "" : url.slice(at)).split("#")[0].split("?");
      let target;
      try {
        target = route(path);
      } catch {
        target = null; // a path which does not decode
      }
      if (!target) throw new HttpError(404, "Not Found");
      if (method !== target.method) throw new HttpError(405, "Method Not Allowed", { allow: target.method });
      const { bundle: data, pool } = await abortable(
        loaded().catch((error) => {
          throw new HttpError(500, `The bundle ${bundleUrl} could not be loaded: ${error.message}`);
        }),
        signal,
      );
      if (target.model !== data.model) throw new HttpError(404, `'${target.model}' is no model of this service.`);
      const runners = { simulate, mapSimulate: simulateMap, figureSimulate: simulateFigure, populationSimulate: simulatePopulation };
      if (target.name in runners) {
        const deadline = deadlineOf(headers, deadlineMs);
        const jobs = deadline === undefined ? {} : { deadlineMs: deadline };
        let answer;
        try {
          answer = await runners[target.name](data, pool, target.model, target.panel, body, signal, jobs);
        } catch (error) {
          if (error instanceof HttpError || error === signal?.reason) throw error;
          const what = { simulate: "panel", mapSimulate: "map panel", figureSimulate: "live figure", populationSimulate: "population panel" }[target.name];
          throw new HttpError(500, `The ${what} '${target.panel}' of the model '${target.model}' did not run: ${error.message}`);
        }
        return json(200, answer);
      }
      const variant = new URLSearchParams(query).get("variant") ?? "";
      if (target.name === "app") {
        const app = answersOf(data, target.model, variant).app;
        if (app === null || app === undefined) throw new HttpError(404, `The model '${target.model}' declares no app.`);
        return json(200, app);
      }
      if (target.name === "population") {
        return json(200, populationOf(data, target.model, target.panel, variant).declaration);
      }
      if (target.name === "map" || target.name === "figure") {
        return json(200, partOf(data, target.model, target.name, target.panel, variant).declaration);
      }
      const answer = panelOf(data, target.model, target.panel, variant);
      return json(200, target.name === "panel" ? answer.declaration : answer.data);
    } catch (error) {
      if (signal?.aborted && error === signal.reason) throw error;
      const failure =
        error instanceof HttpError
          ? { status: error.status, detail: error.message, headers: error.headers }
          : { status: 500, detail: `The endpoint failed: ${error?.message ?? error}`, headers: undefined };
      // a request which fails on the side of the endpoint (a 500) is reported where a page
      // which shows only a short line of its own still leaves a trace (`onError`)
      if (failure.status >= 500 && onError) onError({ status: failure.status, detail: failure.detail, url });
      return json(failure.status, { detail: failure.detail }, failure.headers);
    }
  }

  /** Terminates the workers of the pool of the endpoint (not of a pool it was given). */
  endpoint.close = () => {
    closed = true;
    ownPool?.close();
  };

  return endpoint;
}
