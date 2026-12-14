// The renderer of the figures of sbmlsim in a JavaScript host: a `figure/1` spec becomes the SVG
// the python package draws, byte for byte, its geometry in pixels, or the data point under a
// pointer.
//
//   import { loadPlot } from "sbmlsim-core/plot";
//   const plot = await loadPlot(source);             // `plot.wasm`: a URL, a path, its bytes or its WebAssembly.Module
//   const svg = plot.render(spec);                  // synchronous
//   const { width, height, plots, legend_entries } = plot.geometry(spec);
//   const hit = plot.pick(spec, x, y);              // `null` when no point is near
//   const fills = plot.colors({ scale, values, missing });  // the fills of the polygons of values
//
//   // the figures of a fit (`sbmlsim-fitplots`), built by the module from plain results
//   const { waterfall, goodnessOfFit } = createFitPlots({ plot });
//   const svg = plot.render(waterfall({ runs: fit.runs }));
//
//   // a figure which is asked many times (a pointer moving over it) is prepared once: its spec is
//   // parsed and its layout planned once, and the handle answers without either
//   const figure = plot.prepare(spec);
//   figure.pick(x, y); figure.geometry(); figure.svg(); figure.dispose();
//
// `plot.wasm` is the module of `crates/plot-wasm`, built for `wasm32-wasip1`, whose interface is
// the C ABI of `allocate`, `render`, `geometry`, `pick`, `colors`, `fitplot`, `deallocate` and the handles
// of `prepare`, `render_prepared`, `geometry_prepared`, `pick_prepared` and `release` (see the
// documentation of that crate). Every call writes the spec into the memory of the module, calls the function,
// reads the result and frees every buffer, so nothing outlives a call but the instance.
//
// The module imports five functions of WASI preview1. `random_get` is called once for the seeds
// of the hash maps of the renderer, which decide no byte of a result, and gets the random bytes
// of `crypto.getRandomValues`; `fd_write` collects what the module writes (the message of a
// panic, which the `Error` of a failed instance carries) and the others throw.
//
// A panic aborts the module (a trap, or the error a stub throws) and leaves its memory in an
// unknown state, so the instance is never used again: any exception but a `PlotError` out of a
// call marks the `Plot` broken, that call and every later one of it throw an `Error` saying so,
// and `loadPlot` gives a new one.

const WASI = "wasi_snapshot_preview1";

/** The exports of `plot.wasm` this host calls. */
const PLOT_EXPORTS = [
  "allocate",
  "deallocate",
  "render",
  "geometry",
  "pick",
  "colors",
  "fitplot",
  "prepare",
  "render_prepared",
  "geometry_prepared",
  "pick_prepared",
  "release",
  "memory",
];

/** The most bytes of what the module writes which a `Plot` keeps for a message. */
const MAX_DIAGNOSTICS = 4096;

/** A spec which the renderer refuses, with its message (`path: what is wrong`). */
export class PlotError extends Error {
  constructor(message) {
    super(message);
    this.name = "PlotError";
  }
}

/** Whether this host is Node, whose strings can be paths. */
function isNode() {
  return typeof process !== "undefined" && Boolean(process.versions?.node);
}

/**
 * The bytes of `plot.wasm` from where `source` says, or the module when it is compiled already.
 *
 * @param {URL|string|ArrayBuffer|Uint8Array|WebAssembly.Module} source a URL, a path (Node), the
 *   bytes or the module
 * @returns {Promise<BufferSource|WebAssembly.Module>} the bytes or the module
 */
async function bytesOf(source) {
  if (source instanceof WebAssembly.Module) return source;
  if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) return source;
  if (!(source instanceof URL) && typeof source !== "string") {
    throw new TypeError("loadPlot takes a URL, a path, an ArrayBuffer, a Uint8Array or a WebAssembly.Module");
  }
  const text = String(source);
  // a specifier which is no literal, so a bundle for a browser does not resolve it
  const nodeFs = "node:fs/promises";
  const nodeUrl = "node:url";
  if (/^file:/i.test(text)) {
    if (!isNode()) throw new Error(`plot.wasm: ${text} is a file URL, which only Node reads`);
    const { fileURLToPath } = await import(nodeUrl);
    return (await import(nodeFs)).readFile(fileURLToPath(text));
  }
  if (typeof source === "string" && isNode() && !/^[a-z][a-z0-9+.-]*:\/\//i.test(text)) {
    return (await import(nodeFs)).readFile(source);
  }
  if (typeof source === "string" && !isNode() && !/^[a-z][a-z0-9+.-]*:/i.test(text)) {
    // no file system in a browser: a string is a URL, relative to the page
    const base = globalThis.location?.href;
    source = base ? new URL(text, base) : text;
  }
  let response;
  try {
    response = await fetch(source);
  } catch (error) {
    throw new Error(`plot.wasm: ${text} is read as a URL (a browser has no paths): ${error.message}`, {
      cause: error,
    });
  }
  if (!response.ok) throw new Error(`plot.wasm: ${response.status} for ${text}`);
  return response.arrayBuffer();
}

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });

/**
 * An instance of `plot.wasm`.
 *
 * @param {WebAssembly.Module} module the compiled module
 * @returns {{exports: object, diagnostics: () => string}} the exports and what the module wrote
 */
function instantiate(module) {
  let memory = null;
  let written = "";
  const imports = {};
  for (const { module: from, name, kind } of WebAssembly.Module.imports(module)) {
    if (from !== WASI || kind !== "function") {
      throw new Error(`plot.wasm imports ${from}.${name} (${kind}), which is no function of WASI`);
    }
    imports[name] = () => {
      throw new Error(`plot.wasm called WASI ${name}`);
    };
  }
  // the pointers and lengths of wasm are `i32`s, read unsigned: an address at or above 2 GiB is
  // a negative number in JavaScript
  imports.random_get = (pointer, length) => {
    // `crypto.getRandomValues` takes at most 65536 bytes per call
    const bytes = new Uint8Array(memory.buffer, pointer >>> 0, length >>> 0);
    for (let at = 0; at < bytes.length; at += 65536) {
      globalThis.crypto.getRandomValues(bytes.subarray(at, Math.min(at + 65536, bytes.length)));
    }
    return 0;
  };
  // what the standard library writes before it aborts, i.e. the message of a panic
  imports.fd_write = (fd, iovs, count, nwritten) => {
    const view = new DataView(memory.buffer);
    let total = 0;
    for (let i = 0; i < count >>> 0; i += 1) {
      const pointer = view.getUint32((iovs >>> 0) + 8 * i, true);
      const length = view.getUint32((iovs >>> 0) + 8 * i + 4, true);
      if (written.length < MAX_DIAGNOSTICS) {
        written += new TextDecoder().decode(new Uint8Array(memory.buffer, pointer, length));
      }
      total += length;
    }
    view.setUint32(nwritten >>> 0, total, true);
    return 0;
  };
  const instance = new WebAssembly.Instance(module, { [WASI]: imports });
  memory = instance.exports.memory;
  instance.exports._initialize?.();
  return { exports: instance.exports, diagnostics: () => written.trim().slice(0, MAX_DIAGNOSTICS) };
}

/**
 * The numbers of a column of a `figure/1` spec, in either of its forms: an array of numbers and
 * `null`, or (since 0.78.0) `{"f64": "<base64>"}`, the base64 of its doubles, each the 8 bytes of
 * IEEE 754 binary64 in little endian order. A gap (`null`, or a value which is not finite) is NaN.
 * The renderer reads both forms itself; this is for a page which reads the numbers of a spec.
 * Runs in browsers and Node alike (`atob`, `DataView`).
 *
 * @param {Array<number|null>|{f64: string}} column the column
 * @returns {Float64Array} its numbers, a gap NaN
 * @throws {PlotError} for an object which is no encoded column or whose bytes are no whole doubles
 */
export function columnValues(column) {
  if (Array.isArray(column)) {
    return Float64Array.from(column, (v) => (typeof v === "number" && Number.isFinite(v) ? v : NaN));
  }
  const keys = column !== null && typeof column === "object" ? Object.keys(column) : [];
  if (keys.length !== 1 || keys[0] !== "f64" || typeof column.f64 !== "string") {
    throw new PlotError('a column is an array of numbers or {"f64": "<base64>"}');
  }
  let binary;
  try {
    binary = atob(column.f64);
  } catch {
    throw new PlotError("`f64` is no base64 of doubles");
  }
  if (binary.length % 8 !== 0) {
    throw new PlotError(`\`f64\` holds ${binary.length} bytes, which are no whole doubles of 8 bytes`);
  }
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  const view = new DataView(bytes.buffer);
  const values = new Float64Array(binary.length / 8);
  for (let i = 0; i < values.length; i += 1) {
    const v = view.getFloat64(i * 8, true);
    values[i] = Number.isFinite(v) ? v : NaN;
  }
  return values;
}

/** The text of a spec: its JSON, or the string it is. */
function textOf(spec) {
  const text = typeof spec === "string" ? spec : JSON.stringify(spec);
  if (typeof text !== "string") throw new TypeError("the spec is not JSON");
  return text;
}

/**
 * A value of the input of a fit plot as JSON holds it: a typed array as an array, a number which
 * is not finite as what `sbmlsim-fitplots` reads (`NaN` as `null`, the infinities as the strings
 * `"Infinity"` and `"-Infinity"`), where `JSON.stringify` would write `null` for both and an
 * object for a typed array. A spec keeps `null` for both: the renderer reads no strings there.
 */
function plainValue(_key, value) {
  if (ArrayBuffer.isView(value) && !(value instanceof DataView)) return Array.from(value, plainNumber);
  return typeof value === "number" ? plainNumber(value) : value;
}

function plainNumber(value) {
  if (typeof value !== "number" || Number.isFinite(value)) return value;
  if (Number.isNaN(value)) return null;
  return value > 0 ? "Infinity" : "-Infinity";
}

/** The renderer: one instance of `plot.wasm`, whose calls are synchronous. */
export class Plot {
  #exports;
  #diagnostics;
  #failure = null;

  /**
   * @param {object} exports the exports of an instance of `plot.wasm`
   * @param {() => string} [diagnostics] what the instance wrote, for the message of a failure
   */
  constructor(exports, diagnostics = () => "") {
    this.#exports = exports;
    this.#diagnostics = diagnostics;
  }

  /** The exports of the instance, for the prepared figures of this plot. */
  get _exports() {
    return this.#exports;
  }

  /** Whether an earlier call failed and this instance is unusable. */
  get broken() {
    return this.#failure !== null;
  }

  /** Throws when an earlier call failed. */
  #check() {
    if (this.#failure) {
      throw new Error(`plot.wasm failed in an earlier call (${this.#failure}); the instance is unusable, load a new Plot`);
    }
  }

  /** Marks the instance broken by an exception which is no refusal of a spec, before any free. */
  #note(error) {
    if (!(error instanceof PlotError)) this.#failure ??= error?.message ?? String(error);
  }

  /** Frees buffers, a failing free marks the instance broken. */
  #free(buffers) {
    if (this.#failure) return;
    try {
      for (const [pointer, length] of buffers) this.#exports.deallocate(pointer, length);
    } catch (error) {
      this.#failure = error.message;
    }
  }

  /**
   * Runs `body` on the instance: any exception but a `PlotError` marks it broken.
   *
   * @template T
   * @param {() => T} body the calls into the instance
   * @returns {T} its result
   */
  #guard(body) {
    this.#check();
    try {
      return body();
    } catch (error) {
      if (error instanceof PlotError) throw error;
      this.#note(error);
      const wrote = this.#diagnostics();
      throw new Error(
        `plot.wasm failed (${this.#failure})${wrote ? `: ${wrote}` : ""}; the instance is unusable, load a new Plot`,
        { cause: error },
      );
    }
  }

  /** The text at the two words of `out`, freed; a `PlotError` of it when `status` is not 1. */
  #take(out, status) {
    const exports = this.#exports;
    // the two words of `out`, little endian, at whatever alignment `allocate` gave
    const words = new DataView(exports.memory.buffer, out, 8);
    const pointer = words.getUint32(0, true);
    const length = words.getUint32(4, true);
    let text;
    try {
      text = decoder.decode(new Uint8Array(exports.memory.buffer, pointer, length));
    } finally {
      this.#free([[pointer, length]]);
    }
    if (status !== 1) throw new PlotError(text);
    return text;
  }

  /** Calls `invoke(pointer, length, out)` on the text of a spec and gives the text it answers. */
  #call(spec, invoke) {
    const input = encoder.encode(textOf(spec));
    return this.#guard(() => {
      const exports = this.#exports;
      let pointer = 0;
      let out = 0;
      try {
        pointer = exports.allocate(input.length) >>> 0;
        new Uint8Array(exports.memory.buffer, pointer, input.length).set(input);
        out = exports.allocate(8) >>> 0;
        return this.#take(out, invoke(pointer, input.length, out));
      } catch (error) {
        this.#note(error);
        throw error;
      } finally {
        this.#free([
          [out, 8],
          [pointer, input.length],
        ]);
      }
    });
  }

  /** Calls `invoke(out)` of a prepared figure and gives the text it answers. */
  _callPrepared(invoke) {
    return this.#guard(() => {
      const exports = this.#exports;
      let out = 0;
      try {
        out = exports.allocate(8) >>> 0;
        return this.#take(out, invoke(out));
      } catch (error) {
        this.#note(error);
        throw error;
      } finally {
        this.#free([[out, 8]]);
      }
    });
  }

  /** Releases a handle; nothing for an instance which failed, whose memory is gone with it. */
  _release(handle) {
    if (this.#failure) return;
    this.#guard(() => this.#exports.release(handle));
  }

  /**
   * The SVG of a figure, the bytes of the renderer of the python package.
   *
   * @param {object|string} spec a `figure/1` spec, an object or its JSON text
   * @returns {string} the SVG
   * @throws {PlotError} with `path: what is wrong` for a spec which is refused
   */
  render(spec) {
    return this.#call(spec, (p, n, out) => this.#exports.render(p, n, out));
  }

  /**
   * The geometry of a figure in its pixels: the `width` and `height` it is drawn at (the size of
   * the spec grown by the legends outside the plots, the size of the SVG), its `plots`, their
   * scales and the `legend_entries`.
   *
   * @param {object|string} spec a `figure/1` spec
   * @returns {object} the geometry
   * @throws {PlotError} for a spec which is refused
   */
  geometry(spec) {
    return JSON.parse(this.#call(spec, (p, n, out) => this.#exports.geometry(p, n, out)));
  }

  /**
   * The data point nearest to the pixel `(x, y)` of the figure within `radius` pixels. It parses
   * the spec and plans the layout on every call; a figure which is asked often is `prepare`d.
   *
   * @param {object|string} spec a `figure/1` spec
   * @param {number} x the pixel from the left
   * @param {number} y the pixel from the top
   * @param {number} [radius=8] the reach in pixels
   * @returns {object|null} the point in data units, or `null` when there is none
   * @throws {PlotError} for a spec which is refused
   */
  pick(spec, x, y, radius = 8) {
    return JSON.parse(this.#call(spec, (p, n, out) => this.#exports.pick(p, n, x, y, radius, out)));
  }

  /**
   * The colours `#rrggbb` the renderer fills the polygons of a `polygons` element with, one per
   * value: the colour of the value on the scale, `missing` for a value without one (`null`, not
   * finite, not positive on a log scale). A page recolours a drawn figure with them.
   *
   * @param {{scale: object, values: Array<number|null>, missing?: string}} request the
   *   `scale`, the `values` and the `missing` colour of the element
   * @returns {string[]} the colours
   * @throws {PlotError} with `path: what is wrong` for a request which is refused
   */
  colors(request) {
    return JSON.parse(this.#call(request, (p, n, out) => this.#exports.colors(p, n, out)));
  }

  /**
   * The `figure/1` spec of a plot of a fit, built by `sbmlsim-fitplots` in the module: the spec
   * the python package builds (`sbmlsim_core.fitplots`), which `render` draws. The input is the
   * one of the plot (see `docs/fitplots.md`); typed arrays and numbers which are not finite are
   * read as such, a `NaN` as no value.
   *
   * @param {string} name the plot, a key of `FIT_PLOTS` (`"waterfall"`, `"goodness_of_fit"`, ...)
   * @param {object} input the input of the plot
   * @returns {object} the spec
   * @throws {PlotError} with what is wrong for a plot which is not known or an input which is
   *   refused
   */
  fitPlot(name, input) {
    const request = JSON.stringify({ plot: name, input }, plainValue);
    return JSON.parse(this.#call(request, (p, n, out) => this.#exports.fitplot(p, n, out)));
  }

  /**
   * Parses a spec and plans its layout once, for the many answers of a pointer moving over it.
   *
   * @param {object|string} spec a `figure/1` spec
   * @returns {PreparedFigure} the figure, which holds memory of the module until it is disposed
   * @throws {PlotError} for a spec which is refused
   */
  prepare(spec) {
    const input = encoder.encode(textOf(spec));
    const handle = this.#guard(() => {
      const exports = this.#exports;
      let pointer = 0;
      let out = 0;
      try {
        pointer = exports.allocate(input.length) >>> 0;
        new Uint8Array(exports.memory.buffer, pointer, input.length).set(input);
        out = exports.allocate(8) >>> 0;
        const handle = exports.prepare(pointer, input.length, out);
        if (handle === 0) this.#take(out, 0);
        return handle;
      } catch (error) {
        this.#note(error);
        throw error;
      } finally {
        this.#free([
          [out, 8],
          [pointer, input.length],
        ]);
      }
    });
    return new PreparedFigure(this, handle);
  }
}

/** Releases the handle of a prepared figure which was dropped without `dispose()`. */
const REGISTRY = new FinalizationRegistry(({ plot, handle }) => {
  try {
    plot._release(handle);
  } catch {
    // the instance failed meanwhile: its memory is gone with it
  }
});

/**
 * The plots of `sbmlsim-fitplots` by name, with the name of their function of `createFitPlots`.
 */
export const FIT_PLOTS = Object.freeze({
  waterfall: "waterfall",
  traces: "traces",
  goodness_of_fit: "goodnessOfFit",
  bland_altman: "blandAltman",
  residual_boxplot: "residualBoxplot",
  cost_bar: "costBar",
  parameters: "parameters",
  observables: "observables",
  prediction_bands: "predictionBands",
  profiles: "profiles",
  correlation: "correlation",
  sensitivity: "sensitivity",
  sensitivity_matrix: "sensitivityMatrix",
  chains: "chains",
  marginals: "marginals",
  pairs: "pairs",
});

/**
 * The figures of a fit as functions, each of which gives the `figure/1` spec of its plot for
 * its input (`plot.fitPlot(name, input)`): `waterfall({ runs })` and `traces({ runs })` of the
 * runs of `PetabProblem.fit`, `goodnessOfFit`, `blandAltman`, `residualBoxplot`, `costBar` and
 * `observables` of the measurements with the result of `PetabProblem.evaluate`,
 * `predictionBands` of the measurements with the answer of `PetabProblem.predictEnsemble`,
 * `parameters`, `profiles`, `correlation`, `sensitivity` and `sensitivityMatrix`, and `chains`,
 * `marginals` and `pairs` of the answer of `PetabProblem.sample` (see `docs/fitplots.md`).
 *
 * @param {{plot: Plot}} options the renderer of `loadPlot`, whose module builds the specs
 * @returns {Record<string, (input: object) => object>} the functions by name
 */
export function createFitPlots({ plot } = {}) {
  if (!(plot instanceof Plot)) throw new TypeError("createFitPlots needs the Plot of loadPlot");
  return Object.freeze(
    Object.fromEntries(
      Object.entries(FIT_PLOTS).map(([name, method]) => [method, (input) => plot.fitPlot(name, input)]),
    ),
  );
}

/** A figure of a `Plot` whose spec is parsed and whose layout is planned, see `Plot.prepare`. */
export class PreparedFigure {
  #plot;
  #handle;
  #exports;

  /**
   * @param {Plot} plot the plot which prepared it
   * @param {number} handle the handle of the module
   */
  constructor(plot, handle) {
    this.#plot = plot;
    this.#handle = handle;
    this.#exports = plot._exports;
    // the garbage collector releases a figure which is dropped without `dispose()`
    REGISTRY.register(this, { plot, handle }, this);
  }

  /** The handle, or a throw for a disposed figure. */
  #live() {
    if (this.#handle === 0) throw new Error("the prepared figure is disposed");
    return this.#handle;
  }

  /**
   * The SVG of the figure.
   *
   * @returns {string} the SVG, the bytes of `Plot.render` of its spec
   */
  svg() {
    const handle = this.#live();
    return this.#plot._callPrepared((out) => this.#exports.render_prepared(handle, out));
  }

  /**
   * The geometry of the figure in its pixels.
   *
   * @returns {object} as `Plot.geometry`
   */
  geometry() {
    const handle = this.#live();
    return JSON.parse(this.#plot._callPrepared((out) => this.#exports.geometry_prepared(handle, out)));
  }

  /**
   * The data point nearest to the pixel `(x, y)` within `radius` pixels.
   *
   * @param {number} x the pixel from the left
   * @param {number} y the pixel from the top
   * @param {number} [radius=8] the reach in pixels
   * @returns {object|null} as `Plot.pick`
   */
  pick(x, y, radius = 8) {
    const handle = this.#live();
    return JSON.parse(this.#plot._callPrepared((out) => this.#exports.pick_prepared(handle, x, y, radius, out)));
  }

  /** Frees the figure in the module (a figure dropped without it is freed when it is garbage collected, at a time nobody decides); a disposed figure throws when it is used, and disposing it again does nothing. */
  dispose() {
    if (this.#handle === 0) return;
    const handle = this.#handle;
    this.#handle = 0;
    REGISTRY.unregister(this);
    this.#plot._release(handle);
  }
}

/**
 * Loads `plot.wasm` into a new `Plot`.
 *
 * @param {URL|string|ArrayBuffer|Uint8Array|WebAssembly.Module} source a URL, a path (Node; in a
 *   browser a string is a URL), the bytes of the module or the module compiled already (which a
 *   page that loads several renderers compiles once and is not compiled again)
 * @returns {Promise<Plot>} a renderer of its own instance
 */
export async function loadPlot(source) {
  const bytes = await bytesOf(source);
  const module = bytes instanceof WebAssembly.Module ? bytes : await WebAssembly.compile(bytes);
  const exports = new Set(WebAssembly.Module.exports(module).map((entry) => entry.name));
  const missing = PLOT_EXPORTS.filter((name) => !exports.has(name));
  if (missing.length > 0) throw new Error(`plot.wasm does not export ${missing.join(", ")}`);
  const { exports: instance, diagnostics } = instantiate(module);
  return new Plot(instance, diagnostics);
}
