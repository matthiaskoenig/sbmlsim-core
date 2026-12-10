# JavaScript

The JavaScript host (`js/`) is a set of plain ES modules without dependencies and without Node APIs, so the same files run in Node and in browsers. This page lists the modules and documents the API of each; the semantics of the contracts are on the topic pages they link to.

## Installation

The npm package [`sbmlsim-core`](https://www.npmjs.com/package/sbmlsim-core) carries the modules and, in `runtime/`, the `compiler.wasm`, `engine.wasm`, `mathlib.wasm` and `plot.wasm` (the figure renderer, `crates/plot-wasm`) of its release:

```bash
npm install sbmlsim-core
```

- A page imports the modules from its own files or from a CDN (`https://cdn.jsdelivr.net/npm/sbmlsim-core@0.78.0/panels.mjs`).
- Browsers require a worker script of the page's own origin, so a pool whose module comes from another origin starts its workers through a module of the page's origin.
- A checkout serves `js/` with the runtime of a build (`sbmlsim-core runtime -o js/runtime`, see [Installation](installation.md#building)).
- The version of `js/package.json` is the version of the crates and of `CORE_VERSION`; how a release publishes the package is in [CONTRIBUTING.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/develop/CONTRIBUTING.md#release).

## Modules

| module | import | what it does | API |
|---|---|---|---|
| `loader.mjs` | `sbmlsim-core` | runs `engine.wasm`, `mathlib.wasm` and a `model.wasm`, with the bits of wasmtime | [The loader](#the-loader) |
| `compile.mjs` | `sbmlsim-core/compile` | compiles SBML into `model.wasm` and its description with `compiler.wasm` | [The compiler](#the-compiler) |
| `kernel.mjs` | `sbmlsim-core/kernel` | instantiates the batched kernel of a model, which advances many instances per call | [The batched kernel](#the-batched-kernel) |
| `pool.mjs`, `worker.mjs` | `sbmlsim-core/pool` | a pool of workers which run the loader off the main thread | [The worker pool](#the-worker-pool) |
| `simulate.mjs` | command `sbmlsim-core-simulate` | the CSV of `sbmlsim-core simulate` in Node | [The command line in Node](#the-command-line-in-node) |
| `plot.mjs` | `sbmlsim-core/plot` | renders `figure/1` specs with `plot.wasm` | [Draw a figure](#draw-a-figure) |
| `figure.mjs` | `sbmlsim-core/figure` | makes a drawn figure interactive: legend toggles, selection, read-out of a point | [Interactive figures](#interactive-figures) |
| `hydrate.mjs` | `sbmlsim-core/hydrate` | makes the figures of a static report interactive | [Static reports](#static-reports) |
| `petab.mjs` | `sbmlsim-core/petab` | reads, evaluates and fits a [PEtab v2](petab.md) problem | [PEtab problems](#petab-problems) |
| `fitproblem.mjs` | `sbmlsim-core/fitproblem` | plans the `fit/1` requests of a fit (`fitproblem/1`), compiles its models and fits a request ask/tell (`fitRequest`) | [Fit problems](fitproblem.md#javascript) |
| `fit.mjs` | `sbmlsim-core/fit` | the fit of a document and its analyses: `fit`, `analyses`, `fisher`, `posterior`, `metrics`, `profile`, `predictiveCheck` | [Fit problems](fitproblem.md#javascript) |
| `scan.mjs` | `sbmlsim-core/scan` | plans a `scan/1` in `compiler.wasm`, simulates it with the loader or a pool, and resolves the references of the targets of a design | [Scans](scan.md#javascript) |
| `stats.mjs` | `sbmlsim-core/stats` | every function of `sbmlsim_core.stats` | [The statistics](#the-statistics) |
| `sampling.mjs` | `sbmlsim-core/sampling` | every function of `sbmlsim_core.sampling`: designs, distributions, distrib formulas, domains, the local index | [Sampling](sampling.md#javascript) |
| `sensitivity.mjs` | `sbmlsim-core/sensitivity` | every function of `sbmlsim_core.sensitivity`: global sensitivity analysis and the IPCS classes | [The sensitivity analysis and the chaos expansion](#the-sensitivity-analysis-and-the-chaos-expansion) |
| `chaos.mjs` | `sbmlsim-core/chaos` | every function of `sbmlsim_core.chaos`: the polynomial chaos expansion, its fit and its surrogate | [The sensitivity analysis and the chaos expansion](#the-sensitivity-analysis-and-the-chaos-expansion) |
| `uncertainty.mjs` | `sbmlsim-core/uncertainty` | every name of `sbmlsim_core.uncertainty`: the propagation of uncertainty (`propagation/1`, ask/tell) and the moments of an uncertain value | [Uncertainty](uncertainty.md#javascript) |
| `units.mjs` | `sbmlsim-core/units` | the unit arithmetic of pint (`createUnits`) | [Units](units.md) |
| `summary.mjs` | `sbmlsim-core/summary` | the box and the histogram of a sample (`boxStats`, `histogram`) | [Summaries of a sample](#summaries-of-a-sample) |
| `panels.mjs` | `sbmlsim-core/panels` | the routes of the panel service of sbmlsim, answered inside a page from a bundle | [The panel endpoint](#the-panel-endpoint) |
| `inline.mjs` | global `sbmlsimCore` | the host as one classic script | [The inline build](#the-inline-build) |

The analysis modules (`stats`, `sampling`, `sensitivity`, `chaos`, `uncertainty`, `units`, `scan`, `fitproblem`, `fit`, the fit of `petab`) run the Rust of their crates inside `compiler.wasm`, the code python runs. The modules convert arguments and results, and simulate with the engine of the page where an analysis needs simulations.

## A first simulation

```js
import { readFile } from "node:fs/promises";
import { createRuntime } from "sbmlsim-core";

const runtime = await createRuntime({
  engine: await readFile("js/runtime/engine.wasm"),
  mathlib: await readFile("js/runtime/mathlib.wasm"),
});
const instance = await runtime.instantiate(
  await readFile("model.wasm"),
  await readFile("model.json", "utf8"),
);

const { columns, nRows, values } = instance.simulate({
  contract: "simulation/1",
  start: 0,
  end: 10,
  output: { uniform: { steps: 100 } },
  selections: ["time", "[S]"],
});
console.log(columns, nRows, values); // values: a Float64Array, row major
```

`model.wasm` and `model.json` come from `sbmlsim-core compile`, the [Python](python.md) binding or [the compiler](#the-compiler) of a page. The request is `simulation/1`, the same in every host ([Simulating](simulating.md)).

## A live simulation in this page

The repressilator (Elowitz and Leibler 2000, [BIOMD0000000012](https://www.ebi.ac.uk/biomodels/BIOMD0000000012)) is three repressors in a ring, each repressing the next. Whether the ring oscillates or settles depends on how cooperative the repression is, the Hill coefficient `n`. Move the slider: `compiler.wasm` compiles the SBML of the model in this page, and the engine instantiates and integrates it here, with no server and nothing but the files of this site.

<div class="rp" data-base="../demo/">
<div class="rp-head">
<label class="rp-knob">Hill coefficient <b>n</b><input class="rp-range" name="hill-coefficient" type="range" min="1" max="4" step="0.05" value="2" aria-label="Hill coefficient n"><output class="rp-value">2.00</output></label>
<p class="rp-state">loading the compiler and the engine ...</p>
</div>
<svg class="rp-plot" viewBox="0 0 660 270" role="img" aria-label="The three repressilator proteins PX, PY and PZ over 200 time units. The same numbers are in the table below the figure."></svg>
<details class="rp-table"><summary>The simulated values</summary><div></div></details>
</div>

Below `n` of about 1.5 the ring settles to a steady state; above it the three proteins chase each other around the ring and the amplitude grows with `n`. The engine is the same `engine.wasm` the command line and the python wheel run, so these are the numbers of [the benchmarks](benchmarks.md), computed in the reader's browser.

This is all of it, the loader and the two engine modules taken from the npm package:

```js
import { createRuntime } from "sbmlsim-core";

const fetchBytes = (name) => fetch(name).then((r) => r.arrayBuffer());
const runtime = await createRuntime({
  engine: await fetchBytes("engine.wasm"),
  mathlib: await fetchBytes("mathlib.wasm"),
});
const instance = await runtime.instantiate(
  await fetchBytes("model.wasm"),
  await fetch("model.json").then((r) => r.text()),
);

const simulate = (n) =>
  instance.simulate({
    contract: "simulation/1",
    start: 0,
    end: 200,
    output: { uniform: { steps: 400 } },
    preinit: [["n", n]],          // the one value the slider sets
    changes: [],
    steady_state: null,
    selections: ["time", "PX", "PY", "PZ"],
    settings: {
      relative_tolerance: 1e-8,
      absolute_tolerance: { scalar: 1e-10 },
      maximum_num_steps: 100000,
      maximum_time_step: 0,
      initial_time_step: 0,
      stiff: true,
      linear_solver: "dense",
      jacobian: "auto",
    },
    seed: 0,
  });

const { columns, nRows, values } = simulate(2.0); // values: a Float64Array, row major
```

`instance.simulate` is synchronous and takes one to two milliseconds here, so the slider redraws on every `input` event without a worker. The [benchmarks](benchmarks.md) report 0.2 ms for this model; this simulation runs twice as far, asks for four times the output rows and integrates a hundred times more accurately. The readout above is what the browser measures, coarsened to a tenth of a millisecond as browsers coarsen their clock. Models whose simulations take noticeable time belong in [the worker pool](#the-worker-pool).

The module this page runs is what `compiler.wasm` compiled from the SBML next to it, byte for byte what `sbmlsim-core compile` writes; `docs/demo/` holds the model with the vendored compiler and runtime (`scripts/demo_assets.py`).

<style>
.rp { margin: 1rem 0 1.4rem; --rp-a: #2a78d6; --rp-b: #eb6834; --rp-c: #1baf7a;
  --rp-ink: var(--md-default-fg-color, #1a1a19); --rp-soft: var(--md-default-fg-color--light, #6b6b68);
  --rp-line: var(--md-default-fg-color--lighter, #d6d6d3); }
[data-md-color-scheme="slate"] .rp { --rp-a: #3987e5; --rp-b: #d95926; --rp-c: #199e70; }
.rp-head { display: flex; flex-wrap: wrap; align-items: center; gap: .6rem 1.4rem; margin-bottom: .5rem; }
.rp-knob { display: flex; align-items: center; gap: .6rem; font-size: .82rem; white-space: nowrap; }
.rp-range { width: 15rem; max-width: 40vw; accent-color: var(--rp-a); }
.rp-value { font-variant-numeric: tabular-nums; font-weight: 600; min-width: 2.6rem; }
.rp-state { margin: 0; font-size: .76rem; color: var(--rp-soft); font-variant-numeric: tabular-nums; }
.rp-plot { width: 100%; height: auto; }
.rp-plot text { fill: var(--rp-soft); font-size: 11px;
  font-family: var(--md-text-font-family, system-ui), sans-serif; }
.rp-plot .rp-name { font-size: 12px; font-weight: 600; }
.rp-plot .rp-axis { stroke: var(--rp-line); stroke-width: 1; }
.rp-plot .rp-curve { fill: none; stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; }
.rp-table { margin-top: .4rem; font-size: .76rem; }
.rp-table summary { cursor: pointer; color: var(--rp-soft); }
.rp-table table { font-variant-numeric: tabular-nums; }
.rp-failed { color: var(--rp-ink); }
</style>
<script type="module">
const root = document.querySelector(".rp");
if (root) {
  const base = root.dataset.base;
  const plot = root.querySelector(".rp-plot");
  const state = root.querySelector(".rp-state");
  const range = root.querySelector(".rp-range");
  const value = root.querySelector(".rp-value");
  const table = root.querySelector(".rp-table div");
  const SERIES = [
    { id: "PX", color: "--rp-a" },
    { id: "PY", color: "--rp-b" },
    { id: "PZ", color: "--rp-c" },
  ];
  const SVG = "http://www.w3.org/2000/svg";
  const W = 660, H = 270, L = 52, R = 42, T = 14, B = 34;
  const node = (name, attrs, text) => {
    const e = document.createElementNS(SVG, name);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
    if (text !== undefined) e.textContent = text;
    return e;
  };
  // a round number at or above the largest value, so the axis reads cleanly
  const niceMax = (v) => {
    if (!(v > 0)) return 1;
    const step = 10 ** Math.floor(Math.log10(v));
    return Math.ceil(v / step) * step;
  };
  const draw = (columns, nRows, values, end) => {
    const index = Object.fromEntries(columns.map((c, i) => [c, i]));
    const at = (row, id) => values[row * columns.length + index[id]];
    let peak = 0;
    for (let r = 0; r < nRows; r += 1)
      for (const s of SERIES) peak = Math.max(peak, at(r, s.id));
    const top = niceMax(peak);
    const x = (t) => L + (t / end) * (W - L - R);
    const y = (v) => H - B - (v / top) * (H - T - B);
    plot.replaceChildren();
    plot.append(node("line", { class: "rp-axis", x1: L, y1: H - B, x2: W - R, y2: H - B }));
    plot.append(node("line", { class: "rp-axis", x1: L, y1: T, x2: L, y2: H - B }));
    for (const t of [0, 50, 100, 150, 200]) {
      plot.append(node("text", { x: x(t), y: H - B + 16, "text-anchor": "middle" }, String(t)));
    }
    plot.append(node("text", { x: (L + W - R) / 2, y: H - 4, "text-anchor": "middle" }, "time"));
    for (const v of [0, top / 2, top]) {
      plot.append(node("text", { x: L - 8, y: y(v) + 4, "text-anchor": "end" },
        v >= 1000 ? (v / 1000).toFixed(v % 1000 ? 1 : 0) + "k" : String(Math.round(v))));
      if (v > 0) plot.append(node("line", { class: "rp-axis", x1: L, y1: y(v), x2: W - R, y2: y(v), "stroke-dasharray": "3 4" }));
    }
    const labels = [];
    for (const s of SERIES) {
      const points = [];
      for (let r = 0; r < nRows; r += 1) points.push(x(at(r, "time")) + "," + y(at(r, s.id)));
      const stroke = getComputedStyle(root).getPropertyValue(s.color).trim();
      plot.append(node("polyline", { class: "rp-curve", points: points.join(" "), stroke }));
      labels.push({ id: s.id, stroke, y: y(at(nRows - 1, s.id)) });
    }
    // the name sits at the end of its own curve, so the lines are not read by colour
    // alone; two curves which end together have their names pushed apart instead
    labels.sort((a, b) => a.y - b.y);
    for (let i = 1; i < labels.length; i += 1) {
      labels[i].y = Math.max(labels[i].y, labels[i - 1].y + 13);
    }
    const overflow = labels[labels.length - 1].y - (H - B);
    if (overflow > 0) for (const label of labels) label.y -= overflow;
    for (const label of labels) {
      plot.append(node("text", { class: "rp-name", x: W - R + 6, y: label.y + 4, fill: label.stroke }, label.id));
    }
    const rows = [];
    for (let r = 0; r < nRows; r += 20) {
      rows.push("<tr><td>" + at(r, "time").toFixed(0) + "</td>" +
        SERIES.map((s) => "<td>" + at(r, s.id).toFixed(1) + "</td>").join("") + "</tr>");
    }
    table.innerHTML = "<table><thead><tr><th>time</th>" +
      SERIES.map((s) => "<th>" + s.id + "</th>").join("") +
      "</tr></thead><tbody>" + rows.join("") + "</tbody></table>";
  };
  const request = (n) => ({
    contract: "simulation/1",
    start: 0,
    end: 200,
    output: { uniform: { steps: 400 } },
    preinit: [["n", n]],
    changes: [],
    steady_state: null,
    selections: ["time", "PX", "PY", "PZ"],
    settings: {
      relative_tolerance: 1e-8,
      absolute_tolerance: { scalar: 1e-10 },
      maximum_num_steps: 100000,
      maximum_time_step: 0,
      initial_time_step: 0,
      stiff: true,
      linear_solver: "dense",
      jacobian: "auto",
    },
    seed: 0,
  });
  try {
    const { createCompiler } = await import(base + "compile.mjs");
    const { createRuntime } = await import(base + "loader.mjs");
    const bytes = (name) => fetch(base + name).then((r) => r.arrayBuffer());
    const compiler = await createCompiler({
      compiler: await bytes("compiler.wasm"),
    });
    const runtime = await createRuntime({
      engine: await bytes("engine.wasm"),
      mathlib: await bytes("mathlib.wasm"),
    });
    const sbml = await fetch(base + "repressilator.xml").then((r) => r.text());
    const { wasm, description } = compiler.compile(sbml);
    const instance = await runtime.instantiate(wasm, description);
    const run = () => {
      const n = Number(range.value);
      value.textContent = n.toFixed(2);
      const started = performance.now();
      const out = instance.simulate(request(n));
      const ms = performance.now() - started;
      draw(out.columns, out.nRows, out.values, 200);
      state.textContent = out.nRows + " output rows simulated in this page in "
        + ms.toFixed(2) + " ms";
    };
    range.addEventListener("input", run);
    run();
  } catch (error) {
    state.classList.add("rp-failed");
    state.textContent = "The demo could not run in this browser: " + error.message;
  }
}
</script>

## The loader

```js
import { createRuntime } from "./js/loader.mjs";

// engine and mathlib: WebAssembly.Modules or their bytes
const runtime = await createRuntime({ engine, mathlib });
// modelWasm: a Module or bytes; modelJson: the text of model.json or its object
const instance = await runtime.instantiate(modelWasm, modelJson);
// values: a Float64Array, row major
const { columns, nRows, values } = instance.simulate(request);
```

`createRuntime({ engine, mathlib, console?, maxMemoryPages? })` compiles (or takes) `engine.wasm` and `mathlib.wasm` and checks their imports, their exports and the custom section `sbmlsim.engine` of `engine.wasm` (its minimum memory and output format). `runtime.modules` are the compiled modules, which a worker gets to create a runtime of its own.

`runtime.instantiate(modelWasm, description)` instantiates a memory, mathlib, the model and the engine, linked as the wasmtime host links them, and loads the description into the engine. It is asynchronous: bytes compile with `WebAssembly.compile`, which browsers require on the main thread for modules above a few KB.

An instance is one model in one engine, for one thread:

| method | what it gives |
|---|---|
| `instance.simulate(request)` | runs a `simulation/1` request (an object or its JSON text); `{ columns, nRows, values }`, `values` a `Float64Array` with the bits of wasmtime, NaN payloads included |
| `instance.stats()` | the integrator statistics of the last simulation, named by `STATS_NAMES`: the first `STATS_COUNTS` are counts, the rest the times and steps of the solver state |
| `instance.wasiCalls()` | the engine's calls into WASI; it makes none while it loads or simulates |
| `instance.memoryBytes()` | the size of the instance's memory |
| `instance.stepper({ settings, changes, seed })` | a stepper, advanced one interval at a time ([A stepper](#a-stepper)) |
| `instance.prepare(request, { varying })`, `instance.simulatePrepared(plan, values)` | a fixed request run with new values ([Prepared simulations](#prepared-simulations)) |

- An engine error is an `EngineError` with `kind`: `load`, `request`, `unsupported`, `integration` (with `flag` and `time`) or `internal`. An instance which trapped (`internal`) must not be used again.
- The engine gets WASI preview1 stubs: `fd_write` writes to the console, `proc_exit` throws a `WasiExit`, the environment is empty, and the clock and the random bytes throw.
- The module also exports `toCsv` and `formatNumber` (the CSV of the command line), `MODEL_CONTRACT`, `ENGINE_OUTPUT_FORMAT`, `MAX_MEMORY_PAGES` (65536 pages, 4 GiB), `STATS_NAMES`, `Stepper` and `MAX_STEPPERS`.

### Validated and trusted modules

Byte inputs to `runtime.instantiate` and `pool.addModel` are validated before compilation. A model may import only the engine memory and the supported math functions; defined memories, mutable globals, tables, element and data segments and start functions are rejected. Immutable scalar constant globals are accepted; extended constant initializers are rejected. This keeps reused model instances free of hidden persistent state.

A precompiled `WebAssembly.Module` is a **trusted input**: JavaScript reflection shows its imports and exports but not these sections. Pass bytes, or only modules compiled from bytes which were validated before. Neither the metadata nor these checks prove that arbitrary model code respects the buffers it borrows in the shared engine memory: use models of the compiler, and run untrusted code in workers with resource limits. Loader calls on the main thread are synchronous and cannot be interrupted by an `AbortSignal`.

### The command line in Node

`js/simulate.mjs` writes the CSV of `sbmlsim-core simulate` byte for byte, with the `engine.wasm` and `mathlib.wasm` of `$SBMLSIM_CORE_RUNTIME`, else of `js/runtime`:

```bash
node js/simulate.mjs crates/host/tests/decay-model crates/host/tests/decay-model/request.json [-o out.csv]
```

### A stepper

`instance.stepper({ settings, changes, seed })` is a model of an instance advanced from a given state one interval at a time. Its members are those of the python stepper in camelCase; [Python](python.md#a-stepper) has the semantics and [Rust](rust.md#a-stepper) the events across intervals.

| argument | what it is |
|---|---|
| `settings` | the integrator settings of `simulation/1`, every field left out at its default |
| `changes` | the pre-initialization values of a request: an object, a `Map` or pairs of id and value |
| `seed` | the seed of a request, a number or a `BigInt` in `[0, 2^64)`; the draws of distrib of the model come from it, and a model with draws refuses a stepper without one ([Draws of distrib](simulating.md#draws-of-distrib)) |

```javascript
const stepper = instance.stepper({
  settings: { relative_tolerance: 1e-8, absolute_tolerance: { scalar: 1e-22 } },
  changes: { Vext: 0.3, "[glc_ext]": 5 },
});
const { state, time, steps, rejected } = stepper.advance(6); // from the state and the time of the stepper
const values = stepper.values(["time", "[glc_ext]", "GLC2PYR", "glc_ext'", "uec(GLCIM, glc_ext)"]); // a Float64Array
stepper.setValues({ "[glc_ext]": 4.5 }); // by selection, one after the other
stepper.advance(12, { state: edited, t0: 6 }); // or setState(edited, 6), then advance(12)
stepper.setParameters({ temperature: 277.15 });
const copy = stepper.copy(); // a copy by its state in the same instance
stepper.close(); // releases it in the instance; a closed stepper throws
```

- `stepper.state` and `stepper.parameters` are new `Float64Array`s in the order of `stepper.stateIds` and `stepper.parameterIds`; `stepper.time` is the time of the state.
- The readouts are those of python, including the rates of change `X'` and the elasticities `uec(R, S)`; `setValues` sets by selection one after the other, as `set_values` does.
- The steppers of an instance live in its memory, at most `MAX_STEPPERS` (65536) at once, and run on its thread one call at a time. A refused call is an `EngineError` of kind `request` and changes nothing; a trap of the engine poisons the instance as a simulation does.
- A new stepper or a copy allocates the memory of its integrator at its first advance, with room to spare. An instance whose memory cannot hold another stepper refuses it (`request`), and the steppers made before go on.
- Steppers give the bits of `engine.wasm` in every JavaScript host. These agree with the native engine of the python wheel within the tolerances of the integration, not to the bit ([The engine of the wheel](python.md#the-engine-of-the-wheel)).
- An engine without the exports `engine_stepper_*` (documented in `crates/engine/src/exports/stepper.rs`) raises an error named `UnsupportedError` of kind `unsupported`.

### Prepared simulations

Prepare a fixed request once and run it with a vector of finite values per run. `varying` lists the pre-initialization ids in vector order, concentration ids such as `[A]` included. Entries of the request keep their quantity and position; changes, selections, settings and the steady state stay in the prepared request.

```javascript
const plan = instance.prepare(request, { varying: ["k", "y"] });
try {
  const result = instance.simulatePrepared(plan, [0.5, 2]);
  // result.values is an owned Float64Array, as with simulate().
} finally {
  plan.close();
}
```

- `plan.nValues` is the required vector length.
- A plan belongs to the instance which created it, cannot be cloned or transferred, and refuses use after `close()`; closing twice is safe. An instance holds at most 32 live plans.
- Request errors, including a vector of the wrong length or with non-finite values, leave the instance usable; a trap poisons it as a simulation does.
- The loader reuses one aligned input buffer of the guest for the JSON and the vectors.
- Prepared requests need the exports `engine_prepare`, `engine_simulate_prepared` and `engine_release_prepared`. An engine without them still runs `simulate()`, and `prepare()` raises an error named `UnsupportedError` of kind `unsupported`. Prepared simulations use the contracts `model/2` and `simulation/1` unchanged.

The worker pool offers the same operation asynchronously:

```javascript
const plan = await pool.prepare("model-key", request, { varying: ["k"] });
try {
  const result = await pool.simulatePrepared(plan, [0.5], { signal });
} finally {
  plan.close();
}
```

Each worker prepares a plan lazily for each instance it retains and from then on receives only the vectors; an evicted instance prepares its plans again when needed. Closing a plan releases its worker handles and rejects its queued jobs (a running job may finish). Removing its model invalidates the plan, also when the key is reused later, and closing the pool invalidates every plan. A prepared request counts toward the model byte budget, and queued vectors go through the queue limits, byte limits, cancellation and deadlines of [the pool](#the-worker-pool).

## The compiler

```js
import { createCompiler } from "./js/compile.mjs";

// compilerWasm: a WebAssembly.Module or the bytes of compiler.wasm
const compiler = await createCompiler({ compiler: compilerWasm });
const { wasm, description } = compiler.compile(sbmlText);
const instance = await runtime.instantiate(wasm, description);
```

`compiler.wasm` is the compiler of the command line built for `wasm32-unknown-unknown` (`crates/wasm`: a C ABI of `allocate`, `compile`, `compile_kernel` and `deallocate` over the memory of the module, the options as JSON). A model compiled in a page gives the `model.wasm` and `model.json` of `sbmlsim-core compile` byte for byte (`js/test/compile.test.mjs`). The module reads no files and imports nothing from its host, so a page compiles a document a visitor drops into it without a server. `sbmlsim-core runtime -o DIR` writes it next to `engine.wasm` and `mathlib.wasm`.

`compiler.compile(sbml, options)` returns `{ wasm, description }`, the bytes of the module and the description as an object, which `runtime.instantiate` takes as they are. The call is synchronous and takes a few milliseconds for a model the size of the repressilator, so a page compiles on the main thread; a model of many reactions belongs in a worker next to its simulations. The options are those of [compiling](compiling.md):

| option | default | what it does |
|---|---|---|
| `optimize` | `true` | `false` leaves the optimizer out: the same results, a larger module |
| `jacobian` | `"auto"` | `"auto"`, `"difference-quotient"` or `"analytic"` |
| `parameterJacobian` | `true` | `false` omits the analytic parameter derivatives and their cached constants for ordinary simulations; forward sensitivities then use numerical parameter derivatives |
| `driven` | `[]` | the ids of the species to drive, as `sbmlsim-core compile --driven` drives them: each follows the path `X__value + X__slope * (time - driven__t_ref)` of three parameters, the state `X__exchange` accumulates the amount the model gave to it, and `description.driven` and `description.t_ref` give their indices |

- A document the compiler refuses raises a `CompileError` with the compiler's message.
- One compiler compiles any number of models. `compiler.module` is the compiled `WebAssembly.Module`, which a worker gets to create a compiler of its own.
- `compiler.compileKernel(sbml, { driven })` compiles [the batched kernel](#the-batched-kernel).
- Every buffer of a call into the module is freed when the call ends, also when it throws, and a buffer the module cannot allocate throws an `Error` instead of being written at address 0. `withBuffers` of `compile.mjs` is that call, which the analysis modules use as well.

### The features of `compiler.wasm`

The analyses of the other modules are features of `sbmlsim-wasm`, all on by default, so the one `compiler.wasm` of the package serves every module. PEtab lives in the compiler rather than in a module of its own because `petab_model` compiles the models of a plan: a separate `petab.wasm` would carry the whole compiler again.

| feature | module | size it adds |
|---|---|---|
| `petab` | `petab.mjs` | 340 kB (112 kB gzipped) |
| `fit` | the fit of `petab.mjs`: the optimizers of basin, the objective of `sbmlsim-fit` and the non-compartmental analysis of pkpdutils-core | 409 kB (143 kB gzipped) |
| `stats` | `stats.mjs` | 441 kB (124 kB gzipped) |
| `sensitivity`, `chaos` | `sensitivity.mjs`, `chaos.mjs` | |
| `scan`, `units` | `scan.mjs`, `units.mjs` | |

`cargo build -p sbmlsim-wasm --no-default-features` builds the compiler alone (3.07 MB); `--no-default-features --features petab` builds one which evaluates a problem and fits none (`fit` then says so); `--no-default-features --features fit` leaves out the statistics.

## The batched kernel

```js
import { createCompiler } from "./js/compile.mjs";
import { instantiateKernel } from "./js/kernel.mjs";

// compilerWasm: a WebAssembly.Module or the bytes of compiler.wasm
const compiler = await createCompiler({ compiler: compilerWasm });
const { wasm, description } = compiler.compileKernel(sbmlText, { driven: ["S_ext", "P_ext"] });
// the memory of the caller holds every array of the points; the kernel never grows it
const memory = new WebAssembly.Memory({ initial: 16 });
const kernel = await instantiateKernel({ wasm, mathlib, memory });
kernel.init(n, parameters, state);
// per interval: the path of every driven species of every point into its parameters
// (description.model.driven[i].value, .slope and description.model.t_ref), its accumulator to 0
const failed = kernel.advance(n, state, parameters, control, counts, context, scratch);
// the targets of the assignment rules at the time of every point, into its parameters
kernel.assign(n, state, parameters, control);
```

`compiler.compileKernel(sbml, { driven = [] })` compiles the [batched kernel](compiling.md#a-batched-kernel) of a model (`kernel/2`): the model and its RODAS4 integrator in one module, which advances any number of points per call, e.g. the cells of a tissue. It returns `{ wasm, description }`, byte for byte the `kernel.wasm` and `kernel.json` of `sbmlsim-core compile --kernel` (with `--driven`; `js/test/kernel.test.mjs`). A model the kernel does not integrate (events, delays, algebraic rules) or a species it cannot drive raises a `CompileError` with the message of `compile`.

**Driven species.** `driven` lists the species the kernel drives, e.g. the cells coupled to the blood of a tissue. A driven species leaves the states and follows the path `X__value + X__slope * (t - driven__t_ref)` wherever the math reads it; the state `X__exchange` accumulates the amount the model gave to it (negative for what it took). The drive goes through the parameters, so the arrays and the functions are those of a kernel without driven species. Before each `advance` the caller:

1. writes the path of every species and point into the parameters of the point, at the indices `value` and `slope` of `description.model.driven` and `description.model.t_ref` (both absent without driven species),
2. writes 0 into the accumulators (`exchange`, an index into `description.state_ids`), which after the `advance` hold the amounts exchanged over the interval.

Every call recomputes what the kernel derives from the parameters of each point, so a path, or any other parameter, may change between calls. `init` sets `X__value` to the initial value of the species (where it is NaN) and `X__slope` and `driven__t_ref` to 0.

`instantiateKernel({ wasm, mathlib, memory })` checks that the module imports only `env.memory` and functions of mathlib and exports the three functions of the contract, and instantiates it with mathlib and the caller's `WebAssembly.Memory`. It returns `{ module, memory, init, advance, assign }`. The arguments of the functions are byte offsets into `memory`, each a multiple of 8, of `f64` arrays holding the values of the points one point after the other:

| array | values per point |
|---|---|
| parameters | `description.parameter_ids` |
| state | `description.state_ids` |
| control | `t`, `h`, `done`, `failed` |
| counts | the counts of the integrator |
| context | `t1`, `rtol`, `atol`, `h_min`, `attempts` |
| scratch | `description.scratch_per_point` |

- `init` takes a NaN parameter as not given (it gets its SBML value and initial assignment) and writes both the parameters and the states.
- `advance` makes step attempts for every point which is neither done nor failed, returns the number of failed points, and leaves the targets of the assignment rules in the parameters as they are.
- `assign` evaluates the assignment rules of every point at its time and state and writes their targets (`description.assigned_ids`) into its parameters, so an output which is the target of a rule has its value after an advance.
- All three return -1 and write nothing for invalid arguments. The module exports `KERNEL_CONTRACT` as well.

## The worker pool

A simulation is one synchronous call of the engine. `pool.mjs` runs simulations in a pool of workers, each with a runtime of its own, so a page stays responsive and the points of a scan run in parallel:

<svg class="core-diagram" viewBox="0 10 840 300" xmlns="http://www.w3.org/2000/svg" role="img"
     aria-label="The page calls pool.simulate, which queues requests and hands each to a free worker. Every worker is a module Web Worker with a runtime of its own, holding an instance of the engine, mathlib and the model it was given, so a simulation is one synchronous call inside the worker and the page stays responsive. The results come back to the page as Promises. The pool has as many workers as defaultWorkers gives: the logical processors but one, between 1 and 8.">
  <defs>
    <marker id="pl-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
      <path d="M 0 0 L 10 5 L 0 10 z" fill="currentColor"/>
    </marker>
  </defs>
  <text class="cd-title" x="92" y="30">the page</text>
  <g class="cd-step cd-active">
    <rect x="16" y="40" width="152" height="60" rx="6"/>
    <text x="92" y="64">pool.simulate</text>
    <text class="cd-sub" x="92" y="82">a Promise per point</text>
  </g>
  <line x1="92" y1="106" x2="92" y2="140" marker-end="url(#pl-arrow)"/>
  <g class="cd-step">
    <rect x="16" y="146" width="152" height="52" rx="6"/>
    <text x="92" y="167">the queue</text>
    <text class="cd-sub" x="92" y="185">one point per worker</text>
  </g>
  <line x1="174" y1="172" x2="236" y2="118" marker-end="url(#pl-arrow)"/>
  <line x1="174" y1="172" x2="236" y2="172" marker-end="url(#pl-arrow)"/>
  <line x1="174" y1="172" x2="236" y2="252" marker-end="url(#pl-arrow)"/>
  <text class="cd-title" x="536" y="30">a module Web Worker each, with a runtime of its own</text>
  <g class="cd-instance">
    <rect x="242" y="78" width="420" height="56" rx="6"/>
  </g>
  <text class="cd-sub" x="302" y="112">worker 1</text>
  <g class="cd-module">
    <rect x="360" y="90" width="92" height="32" rx="4"/>
    <text class="cd-sub" x="406" y="110">engine</text>
    <rect x="460" y="90" width="92" height="32" rx="4"/>
    <text class="cd-sub" x="506" y="110">mathlib</text>
    <rect x="560" y="90" width="92" height="32" rx="4"/>
    <text class="cd-sub" x="606" y="110">model</text>
  </g>
  <g class="cd-instance">
    <rect x="242" y="144" width="420" height="56" rx="6"/>
  </g>
  <text class="cd-sub" x="302" y="178">worker 2</text>
  <g class="cd-module">
    <rect x="360" y="156" width="92" height="32" rx="4"/>
    <text class="cd-sub" x="406" y="176">engine</text>
    <rect x="460" y="156" width="92" height="32" rx="4"/>
    <text class="cd-sub" x="506" y="176">mathlib</text>
    <rect x="560" y="156" width="92" height="32" rx="4"/>
    <text class="cd-sub" x="606" y="176">model</text>
  </g>
  <text class="cd-sub" x="452" y="222">...</text>
  <g class="cd-instance">
    <rect x="242" y="236" width="420" height="56" rx="6"/>
  </g>
  <text class="cd-sub" x="302" y="270">worker n</text>
  <g class="cd-module">
    <rect x="360" y="248" width="92" height="32" rx="4"/>
    <text class="cd-sub" x="406" y="268">engine</text>
    <rect x="460" y="248" width="92" height="32" rx="4"/>
    <text class="cd-sub" x="506" y="268">mathlib</text>
    <rect x="560" y="248" width="92" height="32" rx="4"/>
    <text class="cd-sub" x="606" y="268">model</text>
  </g>
  <line x1="668" y1="106" x2="712" y2="106" marker-end="url(#pl-arrow)"/>
  <line x1="668" y1="172" x2="712" y2="172" marker-end="url(#pl-arrow)"/>
  <line x1="668" y1="264" x2="712" y2="264" marker-end="url(#pl-arrow)"/>
  <g class="cd-artifact">
    <rect x="718" y="88" width="106" height="36" rx="4"/>
    <text class="cd-sub" x="771" y="110">rows</text>
    <rect x="718" y="154" width="106" height="36" rx="4"/>
    <text class="cd-sub" x="771" y="176">rows</text>
    <rect x="718" y="246" width="106" height="36" rx="4"/>
    <text class="cd-sub" x="771" y="268">rows</text>
  </g>
  <text class="cd-note" x="771" y="218">back to the page</text>
  <text class="cd-label" x="16" y="226">n is defaultWorkers():</text>
  <text class="cd-label" x="16" y="244">the logical processors</text>
  <text class="cd-label" x="16" y="262">but one, 1 to 8</text>
</svg>

```js
import { createPool } from "./js/pool.mjs";

const pool = await createPool({ engine, mathlib }); // WebAssembly.Modules or bytes
await pool.addModel("decay", modelWasm, modelJson);
const { columns, nRows, values } = await pool.simulate("decay", request, { signal });
pool.close();
```

| call | what it does |
|---|---|
| `createPool(options)` | a Promise of the pool. `engine` and `mathlib` are `WebAssembly.Module`s or bytes; `workers` is the most workers (`defaultWorkers()`: the logical processors but one, 1 to 8); `createWorker(url)` creates one (a module Web Worker without); `workerUrl` is its script (`WORKER_URL`, `worker.mjs` next to `pool.mjs`); the limits are in the table below |
| `pool.addModel(key, model, description)` | a Promise; adds a model under a key: a `WebAssembly.Module` or the bytes of `model.wasm`, and the text of `model.json` or its object |
| `pool.removeModel(key)` | removes a model and the instances workers retain of it; returns whether it existed; refused while its requests are queued or running |
| `pool.hasModel(key)` | whether the pool has a model under a key |
| `pool.simulate(key, request, options?)` | a Promise of `{ columns, nRows, values }`, as `instance.simulate`; `options.signal` drops the request; `options.deadlineMs` and `options.hardAbort` override the pool defaults |
| `pool.prepare(key, request, { varying })`, `pool.simulatePrepared(plan, values, options?)` | [prepared simulations](#prepared-simulations) on the workers |
| `pool.close()` | terminates the workers and rejects every queued and running request |
| `pool.size`, `pool.modules` | the most workers, the compiled runtime |
| `pool.maxMemoryPages`, `pool.maxTotalMemoryBytes` | the effective per-instance and aggregate memory limits |

`engine.wasm`, `mathlib.wasm` and every model are compiled once, on the thread which creates the pool, and posted to the workers as `WebAssembly.Module`s, which a structured clone shares instead of copying. Workers are created when the queue needs them. A worker receives a model before it runs the first request of it, and keeps it until it is evicted. Requests run in the order they were made, one at a time per worker:

- A request whose `signal` aborts is rejected with exactly its reason, including `null`, `false`, `0` and an empty string. A queued request never runs. A running request finishes and its result is discarded, unless `hardAbort: true` terminates and replaces the worker; its deadline stays active after a soft abort.
- An `EngineError` rejects only its request; a worker which crashes rejects the request it ran and is replaced.
- The values are a `Float64Array` whose buffer the worker transfers. They are bitwise the results of the main thread (`js/test/pool.test.mjs`).

The limits of the pool are options of `createPool`:

| option | default | policy |
| --- | --- | --- |
| `deadlineMs` | `30000` | Wall-clock deadline from dispatch, covering worker startup, model instantiation and simulation. A timeout rejects with a `DeadlineError` (exported; its `name` is `TimeoutError`), terminates the worker and lets queued work use a replacement. `0` disables it; a job can override it. Queue waiting and main-thread compilation are excluded. |
| `hardAbort` | `false` | Terminate and replace a running worker when its signal aborts. |
| `maxWorkers` | `32` | Reject a larger `workers` option. |
| `maxQueuedJobs` | `1024` | Reject submissions once this many jobs are waiting; running jobs are additional. |
| `maxQueuedBytes` | 64 MiB | Maximum sum of UTF-8 request bytes waiting in the queue; running jobs are additional and keep the per-request cap. |
| `maxModelBytes` | 128 MiB | Maximum registered model input bytes plus UTF-8 descriptions. Trusted precompiled modules charge their descriptions only, since their code size is unavailable. |
| `maxModels` | `128` | Reject further registered models; `removeModel` frees a slot. |
| `maxWorkerModels` | `8` | Evict the least recently used retained model instance of a worker before it loads another; the compiled modules stay registered. |
| `maxTotalMemoryBytes` | `2147483648` (2 GiB) | Aggregate retained engine linear-memory capacity across `workers * min(maxWorkerModels, maxModels)` instances. |
| `maxMemoryPages` | derived from the aggregate budget | Per-instance linear-memory maximum in 64 KiB pages, forwarded to every worker. An explicit value above the aggregate budget is rejected. The initial memory of the engine must fit. |
| `maxModuleBytes` | 32 MiB | Maximum size of each model or runtime module before compilation. Precompiled trusted modules cannot be measured. |
| `maxDescriptionBytes` | 16 MiB | Maximum UTF-8 JSON bytes per registered description. |
| `maxRequestBytes` | 16 MiB | Maximum UTF-8 JSON bytes per request before queueing. |

The defaults give each instance 32 MiB with eight workers and eight retained models each. For larger instances lower the worker or retention counts, or raise `maxTotalMemoryBytes`: an instance grows to at most `MAX_MEMORY_PAGES` (4 GiB), so one retained instance with `maxTotalMemoryBytes: 2 ** 32` gets the whole wasm32 address space. Choose smaller limits for large models.

- The memory budget covers only the retained engine linear memory. It excludes the fixed private memory of mathlib, the JavaScript heap, JIT code, returned output buffers and memory awaiting garbage collection after an eviction; it is no limit of the process RSS.
- A request object is converted to JSON once at submission, so the queue holds that snapshot; a request string is checked as it is. JSON serialization can allocate before its byte limit is checked.
- A failed `postMessage` of a worker, or the exit of a Node worker, rejects the affected request and frees the slot. Termination relies on the worker implementation of the host.

In Node a worker is a worker thread: `worker.mjs` gets its port from `node:worker_threads` (a dynamic import which never runs in a browser), and the pool takes it through `createWorker`:

```js
import { Worker } from "node:worker_threads";
const pool = await createPool({
  engine,
  mathlib,
  createWorker: (url) => new Worker(url),
});
```

## Draw a figure

`plot.mjs` loads `plot.wasm`, renders a `figure/1` spec to SVG, gives its geometry and picks the data point under a pointer; every call is synchronous. A figure under a moving pointer is prepared once and then answers without parsing the spec again:

```js
import { loadPlot } from "sbmlsim-core/plot";

const plot = await loadPlot(new URL("./plot.wasm", import.meta.url));
const svg = plot.render(spec);
const figure = plot.prepare(spec);
canvas.onpointermove = (e) => show(figure.pick(e.offsetX, e.offsetY));
figure.dispose();
```

- A column of a spec is an array of numbers and `null` (a gap), or `{"f64": "<base64>"}`, the base64 of its doubles in little-endian order, which `Chart.to_json` of the python package writes for long line columns ([the contract](plot.md#the-contract-figure1)). `render`, `prepare`, `attachFigure` and `hydrateFigures` take either form as it is.
- `columnValues(column)` gives a column of either form as a `Float64Array`, a gap as NaN, in browsers and Node alike (`atob` and `DataView`, no `Buffer`).
- `plot.colors({ scale, values, missing })` gives the `#rrggbb` colours the renderer fills the polygons of a `polygons` element with, one per value, `missing` for a value without one.
- A refused spec raises a `PlotError`.

The contract, the classes of the SVG and the measured times are on [Figures](plot.md).

### Interactive figures

`figure.mjs` draws a spec into a container (replacing an SVG already there, e.g. the static figure of a report) and makes it interactive with the DOM alone, also from `file://`:

```js
import { attachFigure } from "sbmlsim-core/figure";

const figure = attachFigure(container, plot, spec, { readout: true, select: true, toggle: true });
figure.hidden();   // the hidden legend groups
figure.selected(); // the selected legend group or null
figure.update(next); // draws another spec, keeping the hidden and selected groups by their id
figure.dispose();  // the static figure again, without listeners

container.addEventListener("sbmlsim-pick", (event) => {
  const { element, polygon, index } = event.detail; // a polygon of a pickable `polygons` element
});
```

`attachFigure(container, plot, spec, options = {})` returns a `FigureHandle`. Its options are `readout`, `select` and `toggle` (each true: the tooltip, the selection by a click and the legend toggles) and `format(value, unit)`, which replaces the default text of a value (4 significant digits and the unit).

| method | what it does |
|---|---|
| `hidden()` | the hidden legend groups |
| `selected()` | the selected legend group or `null` |
| `update(spec)` | draws another spec, keeping the hidden and selected groups by their id; a refused spec raises a `PlotError` and leaves the figure as it was; a spec which differs only in the `values` or the `scale` of `polygons` elements recolours their polygons in place |
| `dispose()` | restores the static figure and removes the listeners |

The behaviour (the classes, attributes and keys are the contract of [Figures](plot.md#semantic-classes-of-the-svg)):

- **Legend.** An entry is a toggle button (click, Enter or Space; `aria-pressed` says whether its group is shown) which hides every element of its group. Shift+Enter selects its group.
- **Selection.** A click on a data point or the line of a curve selects its group and dims the others. Another click on it, or Escape with the focus or the pointer last in the figure, clears the selection.
- **Read-out.** A tooltip (`role="status"`) reads out the point under the pointer with the units of the axes, once per animation frame, never a point of a hidden group and the selected group first. It is announced (`aria-live="polite"`) when a click shows it, not while the pointer moves.
- **State.** The classes `sbmlsim-hidden`, `sbmlsim-selected` and `sbmlsim-dimmed` go on the `[data-element]` groups of the SVG elements (a group of elements, `.sbmlsim-group`, takes none, so an element in it is dimmed once), styled by a stylesheet the module injects once per document (`#sbmlsim-figure-style`).
- **Spec copy.** The figure keeps a private copy of the spec it drew, so a spec changed in place is compared by its content.

**Maps of polygons.** `update(next)` recolours a map of polygons coloured by value (the element `polygons`) without a new layout: when the new spec differs only in the `values` or the `scale` of its `polygons` elements, the fills of their paths get the colours of `plot.colors` and the SVG, its layout and its state stay. Any other change, e.g. a colour bar of a new scale, draws the spec again. In headless Chrome on a laptop, recolouring the 20 bands of a lobule takes 0.2 ms and 1000 hexagons 1.2 ms, against 15 ms and 23 ms for drawing again (1.2 ms and 4.1 ms with the CPU throttled 4 times). A map in play mode, which overwrites the values of its spec and updates every frame, redraws at the 60 frames per second of the display, and at 47 with 1000 polygons on the throttled CPU.

The polygons of a `pickable` element are buttons in their order (`tabindex="0"`, `role="button"`, `aria-label` their id). A click on one, or Enter or Space on the focused one, dispatches the bubbling `CustomEvent` `sbmlsim-pick` on the container with `{ element, polygon, index }`: the id of the element, the id of the polygon and its position. The tooltip reads out its id and its value.

### Static reports

`hydrateFigures` (`hydrate.mjs`) is the page script of a static report. Every `<figure data-figure="KEY">` holds the inline SVG of a figure and, as a direct child, `<script type="application/json" data-figure-spec="KEY">` with its `figure/1` spec (`</` written as `<\/`, which JSON reads back). The static SVG is the direct child of the figure, else the first `<svg>` inside it; `attachFigure` replaces it:

```html
<figure data-figure="dose">
  <svg class="sbmlsim-figure">...</svg>
  <script type="application/json" data-figure-spec="dose">{"contract": "figure/1", ...}</script>
</figure>
```

```js
import { hydrateFigures } from "sbmlsim-core/hydrate";

const handles = await hydrateFigures(document, { wasm: bytes }); // or { plot }
```

A large spec may live beside the page instead, named by `data-figure-spec-src="URL"` on the figure: a classic script which calls `sbmlsimCore.figureSpec(document.currentScript, spec)`. Such a figure is loaded and attached when it comes near the viewport (an `IntersectionObserver` with a margin of 600 px; without one, at once), so a page of many figures loads the numbers only of the figures which are read:

```html
<figure data-figure="dose" data-figure-spec-src="dose.spec.js">
  <svg class="sbmlsim-figure">...</svg>
</figure>
```

```js
// dose.spec.js
sbmlsimCore.figureSpec(document.currentScript, { "contract": "figure/1", ... });
```

`hydrateFigures(root = document, options = {})`:

- returns a promise of the `FigureHandle`s of the figures with an inline spec; a figure whose spec is beside the page attaches later. An inline spec wins over one beside the page.
- `options.wasm` is the source of `plot.wasm` (anything `loadPlot` takes), `options.plot` a `Plot` to reuse instead; a page without a figure loads nothing.
- A figure whose spec does not load, parse or render keeps its static SVG, with one `console.warn` (naming its key when the spec does not parse or render).
- An attached figure gets the attribute `data-hydrated`, which a second call skips, so calling it twice attaches once.

In Python `sbmlsim_core.web.figure_script()` is the script of a report, written once beside its pages (`<script src="figures.js">`): the inline build plus `plot.wasm` as base64 (decoded with `atob`), which calls `hydrateFigures` on `DOMContentLoaded` (or at once when the document is loaded) and warns once when that fails. It loads nothing from the network and works from `file://`.

## PEtab problems

`petab.mjs` evaluates and fits a [PEtab v2](petab.md) problem in a page: the YAML file, the tables and the SBML of its models go in as text or bytes, and the log-likelihood, `chi2`, the priors and the simulation table come out, with no server and no python.

```js
import { createCompiler } from "./js/compile.mjs";
import { createRuntime } from "./js/loader.mjs";
import { openPetab } from "./js/petab.mjs";

// compilerWasm: compiler.wasm with the feature petab (the default), a Module or its bytes
const compiler = await createCompiler({ compiler: compilerWasm });
// or a pool of pool.mjs, openPetab({ compiler, pool, files })
const runtime = await createRuntime({ engine, mathlib });
// the files by their names, as text or bytes
const problem = await openPetab({ compiler, runtime, files });

// at the nominal values, and at a value per estimated parameter
const { llh, chi2, logPrior, simulationTable } = await problem.evaluate();
const atX = await problem.evaluate([0.5, 0.4, 3]);
problem.close();
```

| member | what it is |
| --- | --- |
| `openPetab({ compiler, runtime, files, yaml, options })` | the problem from the contents of its files (an object or a `Map` of names to text or bytes), simulated with a `runtime` or, in its place, a `pool`. `yaml` names its YAML file, by default the one file ending in `.yaml` or `.yml`. `options` are `relativeTolerance` and `absoluteTolerance` of the integrator, `dataAtChange` (`"after"`, `"before"`) and `extension` (`"read"`, `"ignore"`, see [the extension of sbmlsim](petab.md#the-extension-of-sbmlsim)). A problem which cannot be read, planned or compiled raises a `PetabError` with the reason |
| `models`, `parameters`, `nominal`, `lower`, `upper` | the ids of the models and of the estimated parameters (in the order of a point), their nominal values and their bounds (`Float64Array`s) |
| `nSimulations`, `nMeasurements` | the simulations of an evaluation (one per experiment of a model) and the measurements |
| `requests(x)` | the `simulation/1` requests of the simulations at a point, `[{ model, request }]` |
| `simulations(x, { signal })` | the simulations at a point, `[{ model, request, result }]`; `result` is the `{ columns, nRows, values }` of the loader, or `{ error, kind }` of a failed simulation with the `kind` of its `EngineError` |
| `evaluate(x, { simulations, signal })` | `llh`, `chi2`, `logPrior`, `logPriors` (by parameter), `unnormLogPosterior`, `simulated` and `sigma` (per measurement, `Float64Array`s), `failures` (`[{ simulation, message }]`) and `simulationTable` (the text of the PEtab simulation table); from given `simulations` of `simulations(x)` if passed |
| `evaluateSimulations(x, simulations)` | the same, synchronous, from given simulations |
| `fit({ starts, seed, algorithm, maxIterations, gradientTolerance, stepTolerance, costTolerance, maxSeconds, signal, onStep })` | fits the estimated parameters, see [the fit of a problem](#the-fit-of-a-problem) |
| `close()` | drops the problem |

A point `x` is a value per estimated parameter; without one, the nominal values. A failed simulation is listed in `failures` and gives `NaN` for its measurements, so the log-likelihood is `NaN`, as PEtab asks. A log prior outside the support of its prior is `-Infinity`.

The problem, its plan and its likelihood are the Rust of `sbmlsim-petab` in `compiler.wasm`, the same as `sbmlsim-core petab` and `sbmlsim_core.petab`; the module only simulates the requests of the plan with the engine of the page:

1. `openPetab` hands the files to `petab_open`, which reads and plans the problem, compiles every model of the plan with `petab_model` (the SBML with the observables of the problem added) and instantiates it in the `runtime` or adds it to the `pool`.
2. `evaluate(x)` asks `petab_requests` for the `simulation/1` request of every simulation at the point, simulates them (one after the other with a runtime, in parallel on a pool) and hands the results to `petab_evaluate`: the shapes as JSON and the values as the bytes of the `Float64Array`s, so the values cross exactly, `NaN` included.
3. `close()` drops the plan in `compiler.wasm` and the models of the runtime or the pool.

A page therefore evaluates a problem with the bits of the command line. `js/test/petab.test.mjs` compares the simulation table and the log-likelihood with `sbmlsim-core petab` and the pool with the loader, and runs the PEtab test suite at the tolerances of `crates/petab/tests/testsuite.rs`: all 31 cases of PEtab v2 pass, and the 20 of PEtab v1 which sbmlsim converts, as in Rust.

The hydrochlorothiazide fit of pkdb_models ([A fit of sbmlsim as PEtab](petab.md#a-fit-of-sbmlsim-as-petab): 6 parameters, 59 simulations, 777 measurements) evaluates in a page to the log-likelihood of the command line, `1620.2615718892766`, bit for bit, and so does its simulation table:

| host | open (read, plan, compile, instantiate) | an evaluation |
| --- | --- | --- |
| Node 24, the runtime on the main thread | 150 ms | 60 ms |
| Node 24, a pool of 8 workers | 150 ms | 21 ms |
| Chrome (headless), the runtime on the main thread | 220 ms | 145 ms |
| Chrome (headless), a pool of the default workers | 180 ms | 45 ms |
| the command line (`sbmlsim-core petab`, wasmtime on the threads of rayon) | 40 ms (the modules of wasmtime cached) | 30 ms |

The [inline build](#the-inline-build) carries the module as `sbmlsimCore.openPetab`, with `createCompiler`, `createRuntime` and `createPool`, for a page of one file which evaluates a problem with the bytes of `sbmlsim_core.runtime_wasm()`. A page which fits a problem should pass `createPool`, so the simulations of every step run on workers instead of the caller.

### The fit of a problem

`fit` fits the estimated parameters of a problem in the page: the maximum likelihood estimate, or the maximum a posteriori estimate when the parameters carry priors. The optimizer is the one of `sbmlsim-core petab --fit`, `sbmlsim-fit` in `compiler.wasm`, and its simulations run on the engine of the problem:

```js
const fit = await problem.fit(); // from the nominal values, as `sbmlsim-core petab --fit`
fit.x;          // the values of the estimated parameters at the optimum (Float64Array)
fit.objective;  // the negative log-likelihood there (the negative log posterior with priors)

const best = await problem.fit({
  starts: 8, seed: 1,             // the nominal values and 7 points drawn in the box
  maxIterations: 200,
  signal: controller.signal,       // stops every fit at its next step, with its best point
  onStep: ({ start, step, simulations, seconds }) => {},
});
best.runs;      // every fit, in the order of the starts; `best` is the one of the lowest objective
```

| option | what it is |
| --- | --- |
| `starts` | the start points (each a value per estimated parameter), or their number: the nominal values plus points drawn uniformly with `seed` in the space the optimizer searches (`log10` of a parameter with positive bounds); without it the nominal values alone |
| `algorithm` | `"trustRegion"` (trust region reflective, the default), `"levenbergMarquardt"` or `{ differentialEvolution: { seed, population, f, cr, polish } }`, the [optimizers](fitting.md#the-optimizer) of the command line |
| `maxIterations`, `gradientTolerance`, `stepTolerance`, `costTolerance` | the budget and stopping rules of [the optimizer](fitting.md#the-optimizer); `maxIterations` defaults to 100, and a tolerance not given is the relative tolerance of the integrator of the problem, at least `1e-8` ([the fit](petab.md#the-fit)) |
| `maxSeconds`, `signal` | the time the fits may take on the clock of the page, and an `AbortSignal`: either stops the fits at their next step with the best point they reached (`status` `UserRequested`) |
| `onStep` | called after the simulations of every step of every fit, with the index of its `start`, the `step`, the `simulations` it ran and the `seconds` since the fits began |

The answer carries `x`, `objective`, `cost` (the cost of `sbmlsim-fit`: the objective plus the constant `offset` of [the fit](petab.md#the-fit)), `iterations`, `evaluations`, `jacobians`, `status` (why the optimizer stopped, e.g. `RelativeCostTolerance`, `RelativeParamTolerance` or `RelativeCostAndParamTolerance`, see [the answer](fitting.md#the-answer)), `simulations` (the simulations the page ran), `start`, `seconds` and `runs`.

**Ask/tell.** A page cannot call its simulations synchronously (they run on workers and answer later), so the optimizer is driven ask/tell ([`sbmlsim_fit::Asking`](fitting.md#a-fit-whose-host-simulates)). `petab_fit_ask` runs the optimizer in `compiler.wasm` until it needs evaluations the page has not given, and returns the requests of their simulations; `fit` simulates them (in parallel on a pool) and hands them to `petab_fit_tell`. A step asks for everything it needs at once: the residuals of a trial point, the `k` shifted points of a finite-difference jacobian, the members of a generation. The page yields to its events between steps, so a fit on the loader does not freeze the page and a click on stop is heard. `compiler.wasm` imports no clock: the page's clock times the fit.

**Jacobian.** The jacobian is the forward differences of the simulations, as `sbmlsim-core petab --fit` computes it with `JacobianChoice::Auto`. `engine.wasm` writes no sensitivities into its output, so `JacobianChoice::Sensitivities` is native only ([#156](https://github.com/matthiaskoenig/sbmlsim-core/issues/156)).

**Agreement with the command line.** The fit of a page is the fit of the command line: the same definition, optimizer and evaluations, differing only where `engine.wasm` and the native engine differ in the last bits of a double. `js/test/petab-fit.test.mjs` checks the demo problem below and the 49 PEtab test cases whose fit the engine carries: 29 match to the bit and the others agree in the objective to `1e-14`, except three whose objective has no minimum (an estimated noise runs to zero). Where the two optimizers part at their last iterations, the optima agree to `1e-4` or lie in the same valley of the likelihood (a parameter the data do not determine). On the native engine the ask/tell fit is the fit of `Executor::fit` to the bit (`crates/petab/tests/asking.rs`).

The hydrochlorothiazide fit (6 parameters, 59 simulations, 777 measurements, from the nominal values) finds the optimum of the command line, the objective `-1631.5231473` (command line `-1631.5231468`) and the parameters to `1e-6`, after 41 evaluations, 8 iterations and 6136 simulations. These times were measured with optimizer settings which predate the current defaults of [the fit](petab.md#the-fit):

| host | the fit |
| --- | --- |
| Node 24, the runtime on the main thread | 6.4 s |
| Node 24, a pool of 8 workers | 2.1 s |
| the command line (`sbmlsim-core petab --fit`, the native engine on 20 threads) | 0.85 s |

### A problem evaluated in this page

A small PEtab v2 problem runs below, with the `petab.mjs`, `compiler.wasm` and `engine.wasm` of the npm package. Its model converts A into B (`k1`) and B back into A (`k2`). An experiment starts with A at 1 and doses one more unit of A at time 5; A and B are measured twelve times each, with a normal noise of 0.04 (the data are drawn at `k1 = 0.6` and `k2 = 0.25`, the nominal values). Move the slider to evaluate the problem at a new `k1` and the nominal `k2`: the page shows the `llh` and `chi2` of PEtab and the simulated value of every measurement. The button **fit k1 and k2** [fits](#the-fit-of-a-problem) both from the nominal values and shows the problem at the optimum; the slider then moves `k1` at the fitted `k2`.

<div class="pt" data-base="../demo/">
<div class="pt-head">
<label class="pt-knob">rate constant <b>k1</b><input class="pt-range" name="rate-constant-k1" type="range" min="0.2" max="1.5" step="0.01" value="0.6" aria-label="rate constant k1"><output class="pt-value">0.60</output></label>
<button class="pt-fit md-button" type="button" hidden>fit k1 and k2</button>
</div>
<p class="pt-stats"><span>llh <b class="pt-llh">-</b></span><span>chi2 <b class="pt-chi2">-</b></span><span class="pt-nominal"></span></p>
<p class="pt-state">loading the compiler, the engine and the problem ...</p>
<svg class="pt-plot" viewBox="0 0 660 270" role="img" aria-label="The measurements of A and B over 20 time units, the simulation at the chosen k1 and the residual of every measurement. The same numbers are in the table below the figure."></svg>
<details class="pt-table"><summary>The measurements and their simulated values</summary><div></div></details>
</div>

The dots are the measurements, and the thin lines from a dot to its curve the residuals which `chi2` sums, each divided by its noise and squared. The `llh` is largest near the nominal `k1` and falls off on either side: a smaller `k1` leaves too much A, a larger one too much B. The problem is the seven files of `docs/demo/conversion/` (`problem.yaml`, the SBML of the model and the five tables, 3 kB), fetched and handed to `openPetab` as text. At the nominal values the page gives the llh of `sbmlsim_core.petab`, `47.29120890853149`, bit for bit, and a fit in python finds `k1 = 0.63` and `k2 = 0.27`. The curves are a second simulation of the model on a fine grid, with the dose as an increment of A, since the simulations of a problem give only the times of its measurements.

```js
import { createCompiler } from "sbmlsim-core/compile";
import { createRuntime } from "sbmlsim-core";
import { openPetab } from "sbmlsim-core/petab";

const NAMES = ["problem.yaml", "model.xml", "conditions.tsv", "experiments.tsv",
  "observables.tsv", "measurements.tsv", "parameters.tsv"];
const files = Object.fromEntries(await Promise.all(
  NAMES.map(async (name) => [name, await fetch(name).then((r) => r.text())]),
));
const problem = await openPetab({ compiler, runtime, files });

problem.parameters;                    // ["k1", "k2"], the order of a point
const nominal = await problem.evaluate();
const { llh, chi2, simulated } = await problem.evaluate([1.2, problem.nominal[1]]);
```

<style>
.pt { margin: 1rem 0 1.4rem; --pt-a: #2a78d6; --pt-b: #eb6834;
  --pt-ink: var(--md-default-fg-color, #1a1a19); --pt-soft: var(--md-default-fg-color--light, #6b6b68);
  --pt-line: var(--md-default-fg-color--lighter, #d6d6d3); --pt-bg: var(--md-default-bg-color, #ffffff); }
[data-md-color-scheme="slate"] .pt { --pt-a: #3987e5; --pt-b: #d95926; }
.pt-head { display: flex; flex-wrap: wrap; align-items: center; gap: .6rem 1.8rem; margin-bottom: .3rem; }
.pt-knob { display: flex; align-items: center; gap: .6rem; font-size: .82rem; white-space: nowrap; }
.pt-range { width: 15rem; max-width: 40vw; accent-color: var(--pt-a); }
.pt-value { font-variant-numeric: tabular-nums; font-weight: 600; min-width: 2.6rem; }
.pt .pt-fit { margin: 0; padding: .3em 1.1em; font-size: .76rem; }
.pt .pt-fit:disabled { opacity: .5; cursor: progress; }
.pt-stats { display: flex; flex-wrap: wrap; align-items: baseline; gap: .2rem 1.4rem; margin: 0 0 .2rem;
  font-size: .82rem; font-variant-numeric: tabular-nums; }
.pt-stats b { display: inline-block; min-width: 4.4rem; margin-left: .35rem; }
.pt-nominal { color: var(--pt-soft); font-size: .76rem; }
.pt-state { margin: 0 0 .5rem; font-size: .76rem; color: var(--pt-soft); font-variant-numeric: tabular-nums; }
.pt-plot { width: 100%; height: auto; }
.pt-plot text { fill: var(--pt-soft); font-size: 11px;
  font-family: var(--md-text-font-family, system-ui), sans-serif; }
.pt-plot .pt-name { font-size: 12px; font-weight: 600; }
.pt-plot .pt-axis { stroke: var(--pt-line); stroke-width: 1; }
.pt-plot .pt-curve { fill: none; stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; }
.pt-plot .pt-residual { stroke-width: 1; }
.pt-plot .pt-dot { stroke: var(--pt-bg); stroke-width: 1.5; }
.pt-table { margin-top: .4rem; font-size: .76rem; }
.pt-table summary { cursor: pointer; color: var(--pt-soft); }
.pt-table table { font-variant-numeric: tabular-nums; }
.pt-failed { color: var(--pt-ink); }
</style>
<script type="module">
const root = document.querySelector(".pt");
if (root) {
  const base = root.dataset.base;
  const plot = root.querySelector(".pt-plot");
  const state = root.querySelector(".pt-state");
  const range = root.querySelector(".pt-range");
  const value = root.querySelector(".pt-value");
  const llhOut = root.querySelector(".pt-llh");
  const chi2Out = root.querySelector(".pt-chi2");
  const nominalOut = root.querySelector(".pt-nominal");
  const fitButton = root.querySelector(".pt-fit");
  const table = root.querySelector(".pt-table div");
  const NAMES = ["problem.yaml", "model.xml", "conditions.tsv", "experiments.tsv",
    "observables.tsv", "measurements.tsv", "parameters.tsv"];
  // the observables of the problem, the species they read and their colours
  const SERIES = [
    { observable: "obs_a", species: "A", color: "--pt-a" },
    { observable: "obs_b", species: "B", color: "--pt-b" },
  ];
  // the experiment `dosing` of `experiments.tsv`: one unit of A more at this time
  const DOSE_TIME = 5;
  const END = 20, TOP = 2;
  const SVG = "http://www.w3.org/2000/svg";
  const W = 660, H = 270, L = 52, R = 42, T = 14, B = 34;
  const node = (name, attrs, text) => {
    const e = document.createElementNS(SVG, name);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
    if (text !== undefined) e.textContent = text;
    return e;
  };
  const text = async (name) => {
    const response = await fetch(base + "conversion/" + name);
    if (!response.ok) throw new Error(`${name}: ${response.status} ${response.statusText}`);
    return response.text();
  };
  const x = (t) => L + (t / END) * (W - L - R);
  const y = (v) => H - B - (Math.min(v, TOP) / TOP) * (H - T - B);
  const color = (s) => getComputedStyle(root).getPropertyValue(s.color).trim();

  // the curves: the model alone on a fine grid, the dose as an increment of A
  const curveRequest = (k1, k2) => ({
    contract: "simulation/1",
    start: 0,
    end: END,
    output: { uniform: { steps: 400 } },
    preinit: [["k1", k1], ["k2", k2]],
    changes: [{ time: DOSE_TIME, values: [], increments: [["A", 1]] }],
    steady_state: null,
    selections: ["time", "A", "B"],
    settings: {
      relative_tolerance: 1e-8,
      absolute_tolerance: { scalar: 1e-10 },
      maximum_num_steps: 100000,
      maximum_time_step: 0,
      initial_time_step: 0,
      stiff: true,
      linear_solver: "dense",
      jacobian: "auto",
    },
    seed: 0,
  });

  const draw = (curve, measurements, simulated) => {
    const index = Object.fromEntries(curve.columns.map((c, i) => [c, i]));
    const at = (row, id) => curve.values[row * curve.columns.length + index[id]];
    plot.replaceChildren();
    plot.append(node("line", { class: "pt-axis", x1: L, y1: H - B, x2: W - R, y2: H - B }));
    plot.append(node("line", { class: "pt-axis", x1: L, y1: T, x2: L, y2: H - B }));
    for (const t of [0, 5, 10, 15, 20]) {
      plot.append(node("text", { x: x(t), y: H - B + 16, "text-anchor": "middle" }, String(t)));
    }
    plot.append(node("text", { x: (L + W - R) / 2, y: H - 4, "text-anchor": "middle" }, "time"));
    for (const v of [0, 0.5, 1, 1.5, 2]) {
      plot.append(node("text", { x: L - 8, y: y(v) + 4, "text-anchor": "end" }, v.toFixed(1)));
      if (v > 0) plot.append(node("line", { class: "pt-axis", x1: L, y1: y(v), x2: W - R, y2: y(v), "stroke-dasharray": "3 4" }));
    }
    plot.append(node("line", { class: "pt-axis", x1: x(DOSE_TIME), y1: T, x2: x(DOSE_TIME), y2: H - B }));
    plot.append(node("text", { x: x(DOSE_TIME) + 6, y: T + 10 }, "dose of A"));
    const labels = [];
    for (const s of SERIES) {
      const stroke = color(s);
      const points = [];
      for (let r = 0; r < curve.nRows; r += 1) points.push(x(at(r, "time")) + "," + y(at(r, s.species)));
      plot.append(node("polyline", { class: "pt-curve", points: points.join(" "), stroke }));
      labels.push({ id: s.species, stroke, y: y(at(curve.nRows - 1, s.species)) });
    }
    // the residual of every measurement, from the measurement to the simulated value of
    // the problem, and the measurement on top
    measurements.forEach((m, k) => {
      const stroke = color(SERIES.find((s) => s.observable === m.observable));
      plot.append(node("line", { class: "pt-residual", stroke,
        x1: x(m.time), y1: y(m.value), x2: x(m.time), y2: y(simulated[k]) }));
    });
    measurements.forEach((m) => {
      const fill = color(SERIES.find((s) => s.observable === m.observable));
      plot.append(node("circle", { class: "pt-dot", cx: x(m.time), cy: y(m.value), r: 3.6, fill }));
    });
    labels.sort((a, b) => a.y - b.y);
    for (let i = 1; i < labels.length; i += 1) {
      labels[i].y = Math.max(labels[i].y, labels[i - 1].y + 13);
    }
    for (const label of labels) {
      plot.append(node("text", { class: "pt-name", x: W - R + 6, y: label.y + 4, fill: label.stroke }, label.id));
    }
    // what the marks are, top right, where the curves leave room for it
    const key = W - R - 150;
    plot.append(node("circle", { cx: key + 4, cy: T + 8, r: 3.6, fill: color(SERIES[0]), class: "pt-dot" }));
    plot.append(node("text", { x: key + 14, y: T + 12 }, "measured"));
    plot.append(node("line", { x1: key + 78, y1: T + 8, x2: key + 96, y2: T + 8, stroke: color(SERIES[0]), "stroke-width": 2 }));
    plot.append(node("text", { x: key + 102, y: T + 12 }, "simulated"));
  };

  const tabulate = (measurements, evaluation) => {
    const rows = measurements.map((m, k) => {
      const s = evaluation.simulated[k], sigma = evaluation.sigma[k];
      return "<tr><td>" + m.observable + "</td><td>" + m.time + "</td><td>" + m.value.toFixed(3) +
        "</td><td>" + s.toFixed(3) + "</td><td>" + sigma + "</td><td>" + ((m.value - s) / sigma).toFixed(2) + "</td></tr>";
    });
    table.innerHTML = "<table><thead><tr><th>observable</th><th>time</th><th>measured</th>" +
      "<th>simulated</th><th>noise</th><th>residual</th></tr></thead><tbody>" + rows.join("") + "</tbody></table>";
  };

  try {
    const { createCompiler } = await import(base + "compile.mjs");
    const { createRuntime } = await import(base + "loader.mjs");
    const { openPetab } = await import(base + "petab.mjs");
    const bytes = (name) => fetch(base + name).then((r) => r.arrayBuffer());
    const compiler = await createCompiler({ compiler: await bytes("compiler.wasm") });
    const runtime = await createRuntime({
      engine: await bytes("engine.wasm"),
      mathlib: await bytes("mathlib.wasm"),
    });
    const files = Object.fromEntries(
      await Promise.all(NAMES.map(async (name) => [name, await text(name)])),
    );
    const opened = performance.now();
    const problem = await openPetab({ compiler, runtime, files });
    const openMs = performance.now() - opened;
    const { wasm, description } = compiler.compile(files["model.xml"]);
    const model = await runtime.instantiate(wasm, description);
    // the measurements in the order of the table, the order of `simulated` and `sigma`
    const measurements = files["measurements.tsv"].trim().split("\n").slice(1).map((line) => {
      const [observable, , time, value] = line.split("\t");
      return { observable, time: Number(time), value: Number(value) };
    });
    const k1Nominal = problem.nominal[problem.parameters.indexOf("k1")];
    // the k2 of the evaluations: the nominal one, and the one of a fit after it
    let k2 = problem.nominal[problem.parameters.indexOf("k2")];
    const nominal = await problem.evaluate();
    nominalOut.textContent = "llh " + nominal.llh.toFixed(2) + " at the nominal k1 = " + k1Nominal.toFixed(2);
    let busy = false, again = false;
    const run = async () => {
      if (busy) { again = true; return; }
      busy = true;
      try {
        do {
          again = false;
          const k1 = Number(range.value);
          value.textContent = k1.toFixed(2);
          const point = problem.parameters.map((id) => (id === "k1" ? k1 : k2));
          const started = performance.now();
          const evaluation = await problem.evaluate(point);
          const ms = performance.now() - started;
          llhOut.textContent = evaluation.llh.toFixed(2);
          chi2Out.textContent = evaluation.chi2.toFixed(2);
          draw(model.simulate(curveRequest(k1, k2)), measurements, evaluation.simulated);
          tabulate(measurements, evaluation);
          state.textContent = problem.nMeasurements + " measurements evaluated in this page in " +
            ms.toFixed(1) + " ms, the problem opened in " + openMs.toFixed(0) + " ms";
        } while (again);
      } finally {
        busy = false;
      }
    };
    range.addEventListener("input", () => {
      run().catch((error) => {
        state.classList.add("pt-failed");
        state.textContent = "The evaluation failed: " + error.message;
      });
    });
    await run();
    // the fit, with a package whose petab.mjs and compiler.wasm carry it
    if (typeof problem.fit === "function" && compiler.exports?.petab_fit_open !== undefined) {
      fitButton.hidden = false;
      fitButton.addEventListener("click", async () => {
        fitButton.disabled = true;
        range.disabled = true;
        try {
          const fit = await problem.fit({
            onStep: ({ step, simulations }) => {
              state.textContent = "fitting in this page: step " + step + ", " + simulations + " simulations";
            },
          });
          const at = (id) => fit.x[problem.parameters.indexOf(id)];
          k2 = at("k2");
          range.value = String(at("k1"));
          await run();
          nominalOut.textContent = "the fit: k1 = " + at("k1").toFixed(3) + ", k2 = " + k2.toFixed(3) +
            ", llh " + (-fit.objective).toFixed(2) + " after " + fit.iterations + " iterations";
          state.textContent = "fitted in this page in " + (1000 * fit.seconds).toFixed(0) + " ms, " +
            fit.simulations + " simulations of the problem (" + fit.status + ")";
        } catch (error) {
          state.classList.add("pt-failed");
          state.textContent = "The fit failed: " + error.message;
        } finally {
          fitButton.disabled = false;
          range.disabled = false;
        }
      });
    }
  } catch (error) {
    state.classList.add("pt-failed");
    state.textContent = "The demo could not run in this browser: " + error.message;
  }
}
</script>

## The statistics

`stats.mjs` gives a page every function of `sbmlsim_core.stats` ([Statistics](stats.md)): the metrics of a fit, the Fisher information and the posterior, the statistics of draws, the draws and their correlations, the probability statements, the visual predictive check, and the distributions and special functions of scipy (`normCdf`, `normPpf`, `tCdf`, `tPpf`, `chi2Cdf`, `chi2Ppf`, `erf`, `gamma`). Their arguments broadcast as numpy broadcasts them: `stats.chi2Ppf(0.95, [1, 2, 3])` is a `Float64Array` of three quantiles, `stats.erf(0.5)` a number.

```js
import { createCompiler } from "./js/compile.mjs";
import { createStats } from "./js/stats.mjs";

// compilerWasm: compiler.wasm with the feature stats (the default), a Module or its bytes
const stats = createStats({ compiler: await createCompiler({ compiler: compilerWasm }) });

// a fit of two parameters to 20 data points: the jacobian of the residuals, a row per residual
const jacobian = Array.from({ length: 20 }, (_, i) => {
  const t = (10 * i) / 19;
  return [Math.exp(-0.3 * t), -t * Math.exp(-0.3 * t)];
});
const fisher = stats.fisherStatistics(stats.gram(jacobian), 0.05, 20);
const [low, high] = stats.fisherIntervals([1.0, 0.3], fisher.standardErrors, ["LINEAR", "LOG10"], { dof: 18 });
// fisher.rank 2, low [0.89, 0.27], high [1.11, 0.34], Float64Arrays

// 1024 draws of two uniform variables whose normal scores correlate, and their sum
const u = stats.unitPoints(2, 1024, { design: "sobol", seed: 1 });
const z = stats.copula(u, [[1.0, 0.8], [0.8, 1.0]]);
const y = z.map(([a, b]) => a + b);
const [q, qLow, qHigh, n] = stats.quantileCi(y, 0.95);

// is the probability of y > 0.5 above 0.6?
const sides = ["greater", "less", "equivalent"].map((side) => stats.pValues(y.map((v) => v > 0.5), 0.6, side));
const [decision, draws] = stats.decision(...sides, 0.05); // ["accepted", 73]
```

`createStats({ compiler })` takes a compiler of `createCompiler` and is synchronous, as every function is. The functions have the names of python in camelCase (`quantile_ci` is `quantileCi`), and the constants are members by their names (`stats.EPS`, `stats.MARGIN`, `stats.MIXTURE`, ...). These conventions hold for every analysis module (`sampling`, `sensitivity`, `chaos`, `uncertainty`):

- **Arguments.** The required arguments of python are the arguments of the function, in their order; every optional or keyword-only argument is a key of an options object after them, in camelCase: `stats.foldCounts(y, f, { fold: 3 })`, `stats.unitPoints(2, 64, { design: "lhs", seed: 7 })`, `stats.intervalParameters(1, 2, { level: 0.9, lognormal: true })`. An option `undefined` or `null` takes the default of python. An unknown option, a missing argument or a value of another type (a string for a number, a fraction for an integer) is a `TypeError`.
- **Arrays.** An array is an array of numbers or a typed array of numbers (not `BigInt64Array`). Nested arrays are the dimensions of numpy, a matrix an array of its rows, and a number alone an array of no dimension. A matrix of no rows has no nested form: `[]` is a vector of no values. Booleans (`satisfied` of `pValues`) are numbers or booleans, a number true unless it is 0, as numpy converts them.
- **Integers.** An integer is a number or a `BigInt` (a seed of 64 bits); a value outside the integers of the python binding (`i64`, or `u64` for a seed) is a `RangeError`.
- **Results.** A vector is a `Float64Array`, a matrix an array of `Float64Array` rows, a tuple an array (`const [mean, se, n] = stats.meanSe(x)`), a dictionary (that of `fisherStatistics`) an object with its keys in camelCase (`standardErrors`), and `None` is `null`.
- **Errors.** An argument python refuses throws a `StatsError` with the message of python and `kind`, the class of the python exception: `ValueError`, `OverflowError`, `ZeroDivisionError` or `IndexError`. JavaScript cannot tell 1 from 1.0, so where python writes a number into a message as given (`'1'` of `fold=1`), the message has the double (`'1.0'`), as python gives it for `fold=1.0`. An option `null` takes the default where python refuses `None` (`design=None`).

**Same bits as python.** Every function and its argument checks are the Rust of `sbmlsim-stats` in `compiler.wasm`, the code python runs. One C ABI call runs every function, `stats_call(request, request_len, values, values_len, out)` (`crates/wasm/src/stats.rs`): the request is the JSON of `{"function": <python name>, <arguments by their python names>}`, in which a double or an array of doubles is `{"at", "shape"}` into the values (the little-endian bytes of the doubles) and an integer the string of its digits; the answer is the result in the same form, or `{"kind", "message"}` of an error. Every double crosses as its bits, infinities and `-0` included (a `NaN` arrives as a `NaN`; JavaScript keeps no payload), and the functions are deterministic, so a page gives the bits of python and of the crate. `js/test/stats.test.mjs` checks this on about a thousand python calls (`js/test/fixtures/stats.json`, written by `make_stats.py`), errors by kind and message.

## The sensitivity analysis and the chaos expansion

`sensitivity.mjs` and `chaos.mjs` give a page the [global sensitivity analysis](sensitivity.md) of `sbmlsim_core.sensitivity` and the [polynomial chaos expansion](sensitivity.md#polynomial-chaos) of `sbmlsim_core.chaos`: the designs of Saltelli, FAST and Morris, the estimators of their indices, the IPCS classes of a sensitivity or an uncertainty, and the basis, the fit and the surrogate of an expansion.

```js
import { createChaos } from "./js/chaos.mjs";
import { createCompiler } from "./js/compile.mjs";
import { createSensitivity } from "./js/sensitivity.mjs";

const compiler = await createCompiler({ compiler: compilerWasm });
const sensitivity = createSensitivity({ compiler });
const chaos = createChaos({ compiler });

// the Sobol indices of a function of three parameters, a column per element
const points = sensitivity.saltelli(3, 1024, { seed: 1 });
const y = points.map(([a, b, c]) => [a + 2 * b * c]);
const { S1, ST, S1Conf } = sensitivity.sobolIndices(y, 3, { seed: 2 });
sensitivity.classify(S1.map((row) => row[0])); // ["medium", "medium", "medium"]

// the indices of a chaos expansion on 256 points of the Sobol' sequence, and its surrogate
const u = sensitivity.sobolSequence(3, 256, { seed: 3 });
const fit = chaos.fit(u, u.map(([a, b, c]) => [a + 2 * b * c]), { degree: 4, parameters: ["a", "b", "c"] });
fit.firstOrder; // a Float64Array row per parameter
const surrogate = chaos.predict([[0.5, 0.5, 0.5]], fit.multiIndices, fit.coefficients);
```

- The functions follow the conventions of [the statistics](#the-statistics). The options are `seed`, `secondOrder`, `confLevel`, `numResamples`, `resamples`, `kind`, `q`, `maxInteraction`, `degree` and `parameters`; dictionary keys are camelCase (`S1Conf`, `muStar`, `multiIndices`, `candidateLoo`); a refused argument throws a `SensitivityError` or a `ChaosError` with the message and `kind` of python.
- A design without a seed is not scrambled, as `seed=None` of python.
- Every function runs on one thread of the page and gives the bits python gives on any number of threads, so the python option `threads` has no counterpart.
- The C ABI calls are `sensitivity_call` and `chaos_call`, with the request and answer of `stats_call`. The argument checks are the Rust python runs (`sbmlsim_sensitivity::binding`, `sbmlsim_chaos::binding`), so a refused argument has one message in both. `js/test/sensitivity.test.mjs` compares the python calls of `js/test/fixtures/sensitivity.json` (written by `make_sensitivity.py`) bit for bit.

**Large chaos fits.** The QR of a chaos fit is about ten times slower in WebAssembly than natively on one thread, and a page has no threads to spread it over. A sample of 2048 points of 22 inputs with the degree 4 basis and `q = 0.75` (782 terms) and 1000 elements takes 11 s in Node (1.1 s natively on one thread, 0.36 s on 20); 3000 points with 1001 terms and 500 elements take 13 s (2.6 s natively); a basis of 252 terms over 500 points and 2000 elements takes 0.5 s. Fit a large basis in a worker of its own.

## Summaries of a sample

`summary.mjs` summarizes a sample of a population panel, by the bits of `box_stats` and `histogram` of `sbmlsim.sensitivity.plots`:

| function | what it gives |
|---|---|
| `boxStats(values, whis = 1.5)` | the box of the mark `box` |
| `histogram(values, bins = 20)` | the bins of the mark `histogram` |

The module also exports `percentile`, `WHISKERS` and `DEFAULT_BINS`.

## The panel endpoint

[sbmlsim](https://matthiaskoenig.github.io/sbmlsim/) declares the interactive panels of a model (knobs, curves, the study data under them) and serves them with `python -m sbmlsim.serve`; the [sbmlsim-web](https://matthiaskoenig.github.io/sbmlsim-web/) components `<sbmlsim-panel>` and `<sbmlsim-app>` draw them. `panels.mjs` answers the same routes inside a page, from a bundle the service exports, with the simulations on a pool of workers, so an app of panels is a static page without a server.

```js
import { createPanelEndpoint } from "./sbmlsim-core/panels.mjs";

const endpoint = createPanelEndpoint({ bundle: "./bundles/glimepiride/bundle.json" });
// a Response, as fetch gives it
const response = await endpoint("local:glimepiride/api/models/glimepiride/app", {});
```

`createPanelEndpoint(options)` returns a function `(url, init) => Promise<Response>` with the signature of `fetch`. It loads lazily: `bundle.json` and the runtime at the first request, a model at the first simulation which needs it.

| option | what it is |
|---|---|
| `bundle` | the URL of `bundle.json` (relative to the page, or a `URL`) |
| `runtime` | `{ engine, mathlib }`, the URLs of `engine.wasm` and `mathlib.wasm` (or their `WebAssembly.Module`s or bytes); by default `./runtime/engine.wasm` and `./runtime/mathlib.wasm` next to `panels.mjs` |
| `workers` | the most workers of the pool, by default `defaultWorkers()` |
| `createWorker` | creates a worker of the pool, see [the worker pool](#the-worker-pool) |
| `pool` | a pool of `createPool` to run on instead of one of its own, e.g. shared by the endpoints of several bundles |
| `fetch` | loads the files of the bundle and the runtime, by default `globalThis.fetch` |
| `maxRunBytes` | the byte budget of the run cache, including numeric buffers and estimated key and metadata overhead; default `MAX_RUN_BYTES` (64 MiB) |
| `maxRunEntries` | the most completed runs in the cache, default `128` |
| `maxInflightRuns` | the most distinct runs which simulate at once, default `32`; a further run waits in the order it was asked for, and requests of a run, simulating or waiting, join it |
| `maxQueuedSimulations` | the most simulations the endpoints of one pool hand to it at once, default `MAX_QUEUED_SIMULATIONS` (256) and at most the `maxQueuedJobs` of the pool; the others wait in the endpoint in the order they were asked for |
| `deadlineMs` | the deadline of every engine simulation in milliseconds, counted from when a worker takes it (queue waiting does not count), `0` for none; default the `deadlineMs` of the pool (30 s for a pool of its own). A request sets its own with the header `X-Sbmlsim-Deadline-Ms` (`DEADLINE_HEADER`), a whole number from 0 to 2147483647, else a 422. A simulation past its deadline is a failed point (`null`, its index in `failed`, a 200), as the service answers a point past its `--timeout`, and its run is not cached. A request which joins the run of another request gets the points of that run, under the deadline of the request which started it |
| `onError` | called with `{ status, detail, url }` of every answer with a status of 500 or more, whose body carries the same `detail`; by default `console.error` of the status and the detail, `null` for none |

`endpoint.close()` terminates the workers of its own pool (not of a pool it was given). The module also exports `CORE_VERSION` (the version of `js/package.json`), `ENGINE` (`"sbmlsim-core <version>"`, the engine a provenance names), `BUNDLE_CONTRACT`, `PANEL_CONTRACT`, `POPULATION_CONTRACT`, `POPULATION_RESULT_CONTRACT`, `MAX_RUN_BYTES`, `MAX_ID`, `MAX_DRAWS`, `MAX_GRID`, `MAX_POPULATION_SIMULATIONS`, `MAX_QUEUED_SIMULATIONS`, `DEADLINE_HEADER`, `knobValues(knob, n)`, `canonicalJson(value)` and `sha256Hex(text)`.

### The routes

The path is the part of the URL from `/api/` on, so `local:glimepiride/api/...` and `https://example.org/any/api/...` are answered alike. The model id is the one of the bundle. The query `variant` is a key of `answers` of the bundle; a request without one (or with an empty one) is answered from the default variant, the `variant` of the bundle. The routes hang under `/api/models/{model}`:

| route | answer |
|---|---|
| `GET /app[?variant=V]` | the app (`app/1`), a 404 for a model without one |
| `GET /panels/{panel}[?variant=V]` | the declaration of the panel (`panel/1`) |
| `GET /panels/{panel}/data[?variant=V]` | the study data of the panel (`paneldata/1`) |
| `POST /panels/{panel}/simulate` | a simulation, body `{ values?, grid?, variant?, draws? }`, answer `panel/1` |
| `GET /maps/{map}[?variant=V]` | the declaration of a map panel (`mappanel/1`) |
| `POST /maps/{map}/simulate` | a run of a map panel, body `{ values?, variant? }`, answer `panel/1` of one point |
| `GET /figures/{figure}[?variant=V]` | the declaration of a live figure (`livefigure/2`) |
| `POST /figures/{figure}/simulate` | the runs of a live figure, body `{ values?, variant? }`, answer `livefigure/2` |
| `GET /populations/{id}[?variant=V]` | the declaration of a population panel (`populationpanel/1`) |
| `POST /populations/{id}/simulate` | the patients of a population panel at one value of its scan, body `{ values?, scan, variant? }`, answer `populationresult/1` |

#### A panel simulation

A simulation is checked as the service checks it. These are refused with a 422: a knob the panel does not declare, a value outside the bounds of a range knob or none of the choices of a choice knob, a grid of fewer than 1 or more points than the `limits` of the declaration, and a grid over a choice knob of other points than its choices.

The knobs of the grid span the product of their values in C order (the first knob of the declaration slowest). A range knob of `n` points runs `min`, `(min * (n - 1 - i) + max * i) / (n - 1)` for `i` from 1 to `n - 2`, and `max` (`n = 1` runs `min`); a choice knob runs its choices. Every other knob takes its value, or its default. The points of a grid knob may also be given as values, e.g. `{"grid": {"crcl": [110, 45, 10]}}`: they run in the given order, each a valid value of the knob, each given once. This is how a panel of sbmlsim-web runs the values of a scan of its page in one request.

A point is one `simulation/1` request: the start and end of the run of the bundle, its [output](#the-output-of-a-run), the selections of the model and its settings with an absolute tolerance per state, and a pre-initialization sorted by id of the values of the run, the target of every knob (its value times its `factor` plus its `offset`, in model units; `knobValue` handles a temperature in a unit with an offset, e.g. °C into kelvin) and the parameter of every knob (its value). The answer:

| field | what it holds |
|---|---|
| `contract` | `"panel/2"` |
| `spec_hash` | the sha256 of the canonical JSON (sorted keys, no whitespace, every non-ASCII character escaped) of the resolved request: the model, the panel, the query `variant`, the declaration, the sha256 of the SBML, the value of every knob (its default for one the request leaves out), the grid, the draws, the engine and the settings |
| `x` | the times of the bundle, in the unit `units.x` |
| `dims` | one axis per knob of the grid: `{ id, label, unit, values }` |
| `curves` | per curve a row per point of the grid, the values of its selection times its factor; a non-finite value is `null` |
| `units` | the units of the run of the bundle |
| `status` | `{ ok, points, failed }`: a point which does not integrate is a row of `null` in every curve, and its flat index is in `failed` |
| `uncertainty` | the band of the draws, if the request asked for them ([Uncertainty bands](#uncertainty-bands)) |
| `provenance` | `{ model, panel, model_sha256, variant, engine, sbmlsim, seconds, created }`: the variant the bundle simulated, `sbmlsim-core <version>`, and the version of sbmlsim which exported the bundle |

#### Map panels and live figures

Map panels and live figures run without draws; a request with draws is a 422, as the service answers it.

- **A map panel** runs as the panel of every selection it reads, so its answer is that of a panel of one point (a row per curve of the recipe of its run), or of a grid of its knobs, a row per point as a panel answers it. The values of a scan of its page run in one request, each point a run of one state, shared by the requests of that state.
- **A live figure** runs one state of its knobs; a grid is a 422. It runs every simulation of its recipes (`runs`, by the key of the simulation) at the values of its knobs and answers `{ contract: "livefigure/2", spec_hash, elements, provenance, status }`. Per bound element of its declaration it gives the `simulation`, the `x` and the `y` of the selection of its binding (its factor applied, a non-finite value `null`). A binding of `simulation: null` with `points` (keys of runs) and `at` is a curve of one point per run: the row of the run whose delivered x, `(t + x_shift) * x_factor`, equals `at` (the last of two, as the service compares the x it delivers), `null` where a run did not integrate or has no such row; its element carries `points`, `x_unit` and `unit`. `status` is `{ ok, simulations, failed }`, the keys of the simulations which did not integrate.

**Formulas of a live figure.** The curves of the runs of a figure are its selections in model units. `bindings` carries per bound element its `x` (`null` for the time of its run), its `y` and its `yerr` (`null` for none), each `{tree, factor, unit}`. A tree is a number, `["sel", selection]`, `["knob", id]`, `["+" | "-" | "*" | "/" | "^", a, b]`, `["neg", a]` or `["fn", name, ...]` of a numpy function (`exp`, `log`, `log10`, `log2`, `sqrt`, `abs`, `sign`, the trigonometric and hyperbolic functions and their inverses, `minimum`, `maximum`), evaluated row by row on the curves of the run (`evaluate`, `bindingValues`), times `factor` where it is not 1, in `unit`; e.g. `1 - alive` in % or `BILE_RATE / M_liver`. An element with a `yerr` carries it.

- `+ - * /` and the negation give the bits of the service.
- The power `^` and the functions are those of `Math`, each call within `FUNCTION_ULPS` (4) units in the last place of numpy (whose own functions depend on the CPU, its SIMD kernels). A formula carries that difference through its arithmetic, amplified where it cancels (`1 - exp(x)` near 0).
- The power takes the values of numpy where `**` of JavaScript differs (`numpyPower`): `1 ^ NaN` and `NaN ^ 0` are 1, `(-1) ^ ±Infinity` is 1.

#### Population panels

A population panel runs its virtual patients at one value of its scan per request. `scan` is one of the `scan.values` of its declaration (compared as doubles), and the knob of the scan takes it; a knob of `values` takes its value and every other knob its default. An optional knob which is `null` or left out is unknown (its flag 0, its value its default); a knob which is not optional and left out takes its default, so both give the same answer and `spec_hash`.

These requests are refused with a 422, as the service refuses them: a knob the population does not declare, the knob of the scan in `values`, a scan value which is none of its values, `null` for a knob which is not optional, a value outside the bounds of a range knob or none of the choices of a choice knob. A bundle sbmlsim does not write is a 500: a declaration of another contract than `populationpanel/1`, of more patients than `MAX_DRAWS` (256) or of more simulations than `MAX_POPULATION_SIMULATIONS` (4096, patients times scan values), a run without the flag of an optional knob, or a curve which is not in model units.

Every patient is one `simulation/1` request on the population SBML of the recipe: the pre-initialization of the run, the target and parameter of every knob, the flag of every optional knob and the scores of the patient, sorted by id, with the times, changes and forms of the run as a panel run has them. Its scalars are `evaluate` of their trees, in their order, on its curves in model units at the rows of the run (a change after the start gives two rows, before and after; `at` reads the last), with the times of those rows, the knobs, the flags, the draws (the first row of their curves) and the earlier scalars before their factor; each is delivered times its `factor` where it is not 1.

The answer is `{ contract: "populationresult/1", spec_hash, scan, scalars, draws, units, provenance, status }`: per scalar and per draw the value of every patient (non-finite `null`), the unit of every scalar, and `status` `{ ok, patients, failed }`. A patient which does not integrate is `null` in every scalar and draw and its index is in `failed`; a scalar of a patient which integrated may be `null` where its reduction is undefined (the patient is not failed).

The draws, the targets and the integration give the bits of the service, and so do scalars of arithmetic, comparisons, logic, `piecewise`, `at`, `max` and `min`; a scalar with a function is within `FUNCTION_ULPS`, one with a log-linear line within the bound of its closed form. The simulations of a request (at most 256) wait for the slots of the pool as the points of a panel do and are dropped when the request aborts, e.g. when a knob of the page changes.

#### The output of a run

- A run whose `output` is `grid` and which has no `changes` outputs `{"uniform": {"steps": points}}`; its curves have the row of every time once (the state after a dose at its time).
- Every other run outputs its times exactly: for `grid` the grid with the times of its changes after the start (`{"times": [...]}`), for `times` its `times`, for `steps` `"integrator_steps"`. Its timed `changes` (`[time, target, value]`, in model units) are one `simulation/1` change per time together with the doses of that time. Every row is a row of the answer; a change after the start gives two rows, the state before and after it, and the `x` of the recipe lists that time twice.
- For the steps of the integrator the `x` of the recipe is `null`: the answer takes the integration times plus `x_shift` (the time shift of the simulation in the model time unit, nothing added for 0), times `x_factor` (1 without), the factor from model time to the unit of `x`: `(t + x_shift) * x_factor`, the sum first, as the service computes it. An `x` of the recipe is written with the shift. A panel or map panel of integrator steps runs one point, and a grid over it is a 422, since its points have times of their own.

**Steady state.** A recipe with a `steady_state` (`{absolute_tolerance, relative_tolerance, max_time}`) starts from the steady state of the condition of its request: every request carries `steady_state: {preinit: [], ...steady_state}`, so the engine equilibrates the model at the pre-initialization of the request, knob targets included, before the start ([Simulating](simulating.md)). A knob of the condition (a renal function, a body weight) therefore equilibrates again, and a condition which reaches no steady state is a point which did not integrate (`null` curves, its index in `status.failed`). The key of a run includes the steady state, so two recipes which differ only by it share no run.

**Forms.** A recipe carries `forms`, the changes of a formula of the service and the changes of a state of the knobs: `{time, target, constant, terms, at, when}` in model units.

- A form is the value `constant + Σ factor * value(selection)` which the engine evaluates from its state just before the change (the `forms` of a `simulation/1` change), e.g. the medium change of a reservoir `(1 - f)*[X_res] + f*X_fresh`. The service folds the formula with the state of the same integration, so the page answers it to the bit. A change of a state to a number is a form without terms.
- The constant and the factors are numbers or trees of the knobs, computed at the knob values of the request (`evaluate`): `["knob", id]`, `["+", a, b]`, `["-", a, b]`, `["*", a, b]`, `["/", a, b]`, `["neg", a]`, `["^", a, b]`, `["fn", name, ...]` (a function of a live figure tree), the comparisons `["<", a, b]`, `["<=", a, b]`, `[">", a, b]`, `[">=", a, b]`, `["==", a, b]`, `["!=", a, b]`, the logic `["&&", a, b]`, `["||", a, b]`, `["!", a]` (each 1 or 0), and `["piecewise", v1, c1, ..., otherwise]`; a number read as a truth value is true when it is not 0. The arithmetic, comparisons, logic and `piecewise` give the bits of the service; the power and functions are within `FUNCTION_ULPS`.
- A form belongs to the state of its `at` (every knob at its value; `at` absent matches every state) and to the states at which its condition `when`, a tree of the knobs, is not 0 (`null`: every state; `formApplies`). A formula of the service which is a `piecewise` of the knobs, e.g. the loading dose `piecewise(loading, loading > 0, PODOSE)` of a regimen, becomes one form per value under the condition which chooses it, so one of them applies at every state. A choice knob picks a protocol of changes, which a page scans as any knob.
- The times of the forms of every state are output times with two rows each; a run of a state without a change at such a time outputs it once, and the answer repeats it as two rows.

**Conversions.** A curve with a `conversion` (`{factor, offset}`) is its selection times its `factor`, then times the factor of the conversion plus its offset (`curveValue`), e.g. a living fraction as the percent of dead cells.

#### Uncertainty bands

A panel whose run carries an `uncertainty` (the sample of the fit of its model, held in the bundle) answers a band for the `draws` a request asks for. Every point of the grid runs once per draw, with the parameters of the draw set before initialization, as a knob with a `parameter` is set. The answer's `uncertainty` carries:

- `draws`, the number of draws it ran, the `fit` and the `level` of the recipe,
- `band`: per curve one `{ low, high }` per point of the grid, the percentiles of the sample of that point time by time (linear interpolation of the order statistics, as numpy and the service compute them),
- `curves`: per curve the row of every draw, only for a run of one point,
- `failed`: the flat index of every draw which did not integrate, left out of the percentiles.

The draws are the first ones of the sample, which the export writes in latin hypercube order: a prefix of such a sample is a sample of its own, so the band settles as a page asks for more draws instead of jumping. A request which names no draws runs none, and one which asks for more than the sample holds is a 422 rather than cut, so a page never shows a band it did not get. A sample of more than `MAX_DRAWS` (256, `MAX_DRAWS` of `sbmlsim.panel`) is a bundle the endpoint does not run, a 500.

#### Limits, sharing and errors

The limits follow the declaration of sbmlsim (`sbmlsim.panel`): a band over a grid is at most `MAX_GRID` (64) points of `MAX_DRAWS` (256) draws, 16384 simulations; a map panel at most `MAX_GRID` points; a live figure at most `MAX_LIVE_SIMULATIONS` (256) simulations, each a run of its own. Every request the declaration allows runs; none is refused for its size. What bounds the browser is how much runs at once:

- At most `maxInflightRuns` runs simulate at once; the others wait for one to finish.
- At most `maxQueuedSimulations` simulations of the endpoints of one pool are in its queue (bounded by `maxQueuedJobs` of the pool, 1024 by default); the others wait in the endpoint, in order, as closures rather than requests.
- The draws of every point of a grid are a run of their own whose band is read as soon as they are back, so a request holds the results of the runs which simulate, not of the whole grid.

Runs are shared: the points of one model, end and pre-initialization are one run, so the panels of a page which show one state, each with its own curves, cost one scan. A run in flight is joined; a successful finished run is kept in a cache bounded by bytes and entries, the least recently used evicted first. A run with a failed point is not cached, so a transient failure can recover and failed runs cannot pile up at zero accounted bytes. A request whose `signal` aborts is rejected with its reason, as `fetch` is; a run is dropped when every request waiting for it has aborted.

An error is `{"detail": "..."}` with the status of the service:

| status | when |
|---|---|
| 404 | a route, model or panel which does not exist, a model without an app |
| 405 | a route of another method, with `Allow` |
| 422 | a refused request |
| 500 | a bundle or model which does not load, a run which fails other than by integration |

The `detail` is the reason, which a client shows or logs. A 500 is also handed to `onError` (by default `console.error`), since it is a failure of the page and not of the request. `spec_hash` identifies what this endpoint simulated; it is not a hash of the service, whose engine and settings differ.

### The bundle, `panelbundle/6`

`python -m sbmlsim.serve --model id=module:attribute --export DIR` writes the bundle of every model it is given into `DIR/<model id>/`:

```text
DIR/<model id>/bundle.json
DIR/<model id>/models/<model key>/model.xml     the SBML the export writes
DIR/<model id>/models/<model key>/model.wasm    sbmlsim-core compile
DIR/<model id>/models/<model key>/model.json    sbmlsim-core compile
```

`bundle.json` holds what the service answers, so the endpoint resolves nothing itself:

- `contract` is `"panelbundle/6"`; the endpoint refuses a bundle of another contract, and a live figure declaration of another contract than `livefigure/2`. Next to it: `model` (the model id of the routes), `variant` (the default variant: the key of `answers` that a request without a variant is answered from), `title`, `sbmlsim` (the version which exported it) and `created` (absent in a bundle written without the time of its export).
- `answers`: per query `variant` (every variant the app is served in, the default first) the `app` (or `null`); per panel its `declaration`, its `data` and its `run`; per map panel (`maps`) its `declaration` and its `run`; per live figure (`figures`) its `declaration` and its `runs` by simulation key; per population panel (`populations`) its `declaration` and its `run`. A key `""`, a missing `variant` or a `variant` which is no key of `answers` is refused with a 500.
- A `run`: the `variant` and the `model` (a key of `models`) it simulates, the `model_sha256` of its SBML, `start`, `end`, `points` (intervals, `points + 1` rows), its `changes`, `output` and `times` (see [the output of a run](#the-output-of-a-run)), the delivered `x` (`null` for the integrator steps, else with the shift), its `x_factor` and `x_shift` (the time shift in the model time unit, 0 for none), its `steady_state` (`null` or `{absolute_tolerance, relative_tolerance, max_time}`), the `units`, the `curves` (per curve id the `selection`, the `factor` from the model unit to the delivered one, and the `conversion` of a converted curve), its `forms`, the `preinit` (pairs in model units) and the `knobs` (per knob id its `target`, `factor`, `parameter` and `unit`).
- The `run` of a population panel is the `run` of a panel on the population SBML (its own model key and directory, with the absolute tolerances of that model), whose initial assignments draw every patient from its scores, the knob parameters and the flags. It adds `known` (per optional knob the parameter of its flag), `scores` (`{parameters, values}`, the score parameters and a row per patient), `draws` (per draw the curve of its parameter), `scalars` (`[{id, tree, factor, unit}]` in their order: the formula tree of each and the factor from its derived unit into its delivered `unit`) and `scan` (`{knob, values}`).
- The `uncertainty` of a `run`, for a model whose parameters carry one: the `fit` it comes from, the `level` of the band, the `seed` of the sample, the `default_draws` a client asks for and the `max_draws` it may ask for, the `parameters` (model ids) and the `draws`, one vector per draw in the order of the parameters and in model units.
- `models`: per model key the `sbml` and the `compiled` directory (relative to `bundle.json`), its `variant`, the `selections` every panel run on it reads, the `settings` of `simulation/1` and the `absolute_tolerances` per state id, which the endpoint turns into a `per_state` tolerance in the order of the `states` of `model.json` (the scalar tolerance for a state without one). Model keys which name the same `compiled` directory share its compiled model: the endpoint loads it once and adds it to the pool once, so a worker instantiates it once.

No simulation semantics live in JavaScript. The export compiles the formulas of the derived targets of a panel into the model: one parameter `panel_knob__<knob id>` per knob a formula reads and one initial assignment per derived target, so a model key is the variant, or the variant and a hash of its derived targets. Unit conversions are factors, and the export computes the output times.

### A static panel app

1. Export the bundle with sbmlsim:

    ```bash
    python -m sbmlsim.serve --model glimepiride=pkdb_models.models.glimepiride:MODEL --export site/bundles
    ```

2. Compile every model of the bundle into its directory (prepared first, see [Compiling a model](compiling.md#preparing-a-model)):

    ```bash
    for dir in site/bundles/glimepiride/models/*/; do
      uv run scripts/prepare_model.py "$dir/model.xml" -o "$dir/prepared.xml"
      sbmlsim-core compile "$dir/prepared.xml" -o "$dir"
    done
    ```

3. Copy the JavaScript host and the runtime next to the page, the runtime in `runtime/` next to `panels.mjs`:

    ```bash
    mkdir -p site/sbmlsim-core
    cp js/loader.mjs js/pool.mjs js/worker.mjs js/panels.mjs site/sbmlsim-core/
    sbmlsim-core runtime -o site/sbmlsim-core/runtime
    ```

4. Register the endpoint with sbmlsim-web and point the elements at it. An element whose `endpoint` starts with `local:` is answered by the function registered under that name; it waits for the registration, so the module script may run after the elements connected. `sbmlsim-web.iife.js` is the IIFE build of sbmlsim-web (its documentation has the URL of a pinned release), which defines the global `sbmlsimWeb`:

    ```html
    <script src="sbmlsim-web.iife.js"></script>
    <script type="module">
      import { createPanelEndpoint } from "./sbmlsim-core/panels.mjs";
      sbmlsimWeb.registerEndpoint("local:glimepiride", createPanelEndpoint({ bundle: "./bundles/glimepiride/bundle.json" }));
    </script>
    <sbmlsim-app endpoint="local:glimepiride" model="glimepiride"></sbmlsim-app>
    ```

5. Serve the directory from any static server, e.g. GitHub Pages. The workers are module workers, so the page must be served over HTTP(S), not opened as a file. `sha256Hex` uses `crypto.subtle`, which a browser has only in a secure context (HTTPS or localhost), and a digest in plain JavaScript elsewhere.

The components, their attributes and `registerEndpoint` are documented with [sbmlsim-web](https://matthiaskoenig.github.io/sbmlsim-web/), which has the glimepiride app as an example.

### A panel app of one file

`createInlineEndpoint({ bundle, files, engine, mathlib, workers })` of [the inline build](#the-inline-build) answers the routes of a bundle held in memory: the bundle as an object, its compiled models as bytes by their path in the bundle, the runtime as bytes. Its pool starts its workers as classic workers from a `blob:` URL of the worker the script embeds (`WORKER_SOURCE`). A page which embeds the script, the runtime, the bundle and its models needs neither a server nor the network and opens from `file://` too. The python package ships the build with the runtime ([Python](python.md#a-page-of-one-file)); sbmlsim writes the app of a model as such a page.

## The inline build

`js/inline.mjs` is the host as one classic script with the global `sbmlsimCore`, built with esbuild by `node js/build.mjs` into `python/sbmlsim_core/web/sbmlsim-core.js` (committed and checked by the tests). The python package returns it from `sbmlsim_core.web.script()` and ships it with the runtime ([Python](python.md#a-page-of-one-file)). Its members:

| area | members |
|---|---|
| simulation | `createRuntime`, `createCompiler`, `CompileError`, `createPool` |
| figures | `loadPlot`, `Plot`, `PlotError`, `attachFigure`, `FigureHandle`, `formatValue`, `hydrateFigures`, `figureSpec` |
| PEtab | `openPetab`, `PetabError` |
| analyses | `createStats`, `createSampling`, `createSensitivity`, `createChaos`, `createUncertainty` and their errors (`StatsError`, `SamplingError`, `SensitivityError`, `ChaosError`, `UncertaintyError`) |
| summaries | `boxStats`, `histogram` |
| panels | `createInlineEndpoint`, `blobWorkers`, `WORKER_SOURCE`, `BUNDLE_CONTRACT`, `CORE_VERSION`, `ENGINE` |
