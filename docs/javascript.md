# JavaScript

The JavaScript host (`js/`) is a set of plain ES modules without dependencies or Node APIs, so the same files run in Node and in browsers.

## Installation

The npm package [`sbmlsim-core`](https://www.npmjs.com/package/sbmlsim-core) carries the modules and, in `runtime/`, `compiler.wasm`, `engine.wasm`, `mathlib.wasm` and `plot.wasm`:

```bash
npm install sbmlsim-core
```

- A page imports the modules from its own files or a CDN (`https://cdn.jsdelivr.net/npm/sbmlsim-core@0.110.0/panels.mjs`).
- Browsers require worker scripts of the page's origin, so a pool loaded from another origin starts its workers through a module of the page's origin.
- A checkout serves `js/` with the runtime of a build (`sbmlsim-core runtime -o js/runtime`, see [Installation](installation.md#building)).

## Modules

| module | import | what it does |
|---|---|---|
| `loader.mjs` | `sbmlsim-core` | [runs `engine.wasm`, `mathlib.wasm` and a `model.wasm`](#the-loader) |
| `compile.mjs` | `sbmlsim-core/compile` | [compiles SBML in the page](#the-compiler) |
| `kernel.mjs` | `sbmlsim-core/kernel` | [the batched kernel of a model](#the-batched-kernel) |
| `pool.mjs`, `worker.mjs` | `sbmlsim-core/pool` | [runs the loader on workers](#the-worker-pool) |
| `simulate.mjs` | command `sbmlsim-core-simulate` | [`sbmlsim-core simulate` in Node](#the-command-line-in-node) |
| `plot.mjs` | `sbmlsim-core/plot` | [renders `figure/1` specs](#draw-a-figure) |
| `figure.mjs` | `sbmlsim-core/figure` | [makes a drawn figure interactive](#interactive-figures) |
| `hydrate.mjs` | `sbmlsim-core/hydrate` | [makes a static report interactive](#static-reports) |
| `petab.mjs` | `sbmlsim-core/petab` | [reads, evaluates and fits a PEtab v2 problem](#petab-problems) |
| `results.mjs` | `sbmlsim-core/results` | [writes and reads a store of results](#a-store-of-results) (`results/1`) |
| `fitproblem.mjs` | `sbmlsim-core/fitproblem` | [plans and fits the `fit/1` requests of a `fitproblem/1`](fitproblem.md#javascript) |
| `fit.mjs` | `sbmlsim-core/fit` | [`fit`, `analyses`, `fisher`, `posterior`, `metrics`, `profile`, `predictiveCheck`, `sample`](fitproblem.md#javascript) |
| `scan.mjs` | `sbmlsim-core/scan` | [plans and simulates a `scan/1`](scan.md#javascript) |
| `stats.mjs` | `sbmlsim-core/stats` | [`sbmlsim_core.stats`](#the-statistics) |
| `sampling.mjs` | `sbmlsim-core/sampling` | [`sbmlsim_core.sampling`](sampling.md#javascript) |
| `sensitivity.mjs` | `sbmlsim-core/sensitivity` | [`sbmlsim_core.sensitivity`](#the-sensitivity-analysis-and-the-chaos-expansion) |
| `chaos.mjs` | `sbmlsim-core/chaos` | [`sbmlsim_core.chaos`](#the-sensitivity-analysis-and-the-chaos-expansion) |
| `uncertainty.mjs` | `sbmlsim-core/uncertainty` | [`sbmlsim_core.uncertainty`](uncertainty.md#javascript) |
| `units.mjs` | `sbmlsim-core/units` | [the unit arithmetic of pint](units.md) |
| `summary.mjs` | `sbmlsim-core/summary` | [the box and histogram of a sample](#summaries-of-a-sample) |
| `panels.mjs` | `sbmlsim-core/panels` | [the panel service of sbmlsim in a page](#the-panel-endpoint) |
| `inline.mjs` | global `sbmlsimCore` | [the host as one classic script](#the-inline-build) |

The analysis modules run the Rust of their crates inside `compiler.wasm`, the code python runs, and simulate with the engine of the page where an analysis needs simulations.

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

`model.wasm` and `model.json` come from `sbmlsim-core compile`, the [Python](python.md) binding or [the compiler](#the-compiler). The request is `simulation/1` ([Simulating](simulating.md)).

## A live simulation in this page

The repressilator ([BIOMD0000000012](https://www.ebi.ac.uk/biomodels/BIOMD0000000012)) is three repressors in a ring; whether it oscillates depends on the Hill coefficient `n`. Move the slider: `compiler.wasm` compiles the SBML and the engine integrates it in your browser, without a server.

<div class="rp" data-base="../demo/">
<div class="rp-head">
<label class="rp-knob">Hill coefficient <b>n</b><input class="rp-range" name="hill-coefficient" type="range" min="1" max="4" step="0.05" value="2" aria-label="Hill coefficient n"><output class="rp-value">2.00</output></label>
<p class="rp-state">loading the compiler and the engine ...</p>
</div>
<svg class="rp-plot" viewBox="0 0 660 270" role="img" aria-label="The three repressilator proteins PX, PY and PZ over 200 time units. The same numbers are in the table below the figure."></svg>
<details class="rp-table"><summary>The simulated values</summary><div></div></details>
</div>

Below `n` of about 1.5 the ring settles to a steady state; above it the proteins oscillate. The code:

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

`instance.simulate` is synchronous and fast enough to redraw on every `input` event; slower models belong in [the worker pool](#the-worker-pool).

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

`createRuntime({ engine, mathlib, console?, maxMemoryPages? })` compiles (or takes) `engine.wasm` and `mathlib.wasm` and checks them. `runtime.modules` are the compiled modules, from which a worker creates its own runtime. `runtime.instantiate(modelWasm, description)` is asynchronous, since browsers require `WebAssembly.compile` for modules above a few KB on the main thread.

An instance is one model in one engine, for one thread:

| method | what it gives |
|---|---|
| `instance.simulate(request)` | `{ columns, nRows, values }` of a `simulation/1` request (object or JSON); `values` a `Float64Array`, bitwise identical on every host |
| `instance.stats()` | the integrator statistics of the last simulation, named by `STATS_NAMES`; the first `STATS_COUNTS` are counts |
| `instance.wasiCalls()` | the engine's calls into WASI (none while it loads or simulates) |
| `instance.memoryBytes()` | the size of the instance's memory |
| `instance.stepper({ settings, changes, seed })` | [a stepper](#a-stepper) |
| `instance.prepare(request, { varying })`, `instance.simulatePrepared(plan, values)` | [prepared simulations](#prepared-simulations) |

- An engine error is an `EngineError` with `kind` `load`, `request`, `unsupported`, `integration` (with `flag` and `time`) or `internal`. An instance which trapped (`internal`) must not be used again.
- WASI is stubbed: `fd_write` writes to the console, `proc_exit` throws a `WasiExit`, the clock and random bytes throw.
- Other exports: `toCsv`, `formatNumber`, `MODEL_CONTRACT`, `ENGINE_OUTPUT_FORMAT`, `MAX_MEMORY_PAGES` (65536 pages, 4 GiB), `STATS_NAMES`, `Stepper`, `MAX_STEPPERS`.

### Validated and trusted modules

Model bytes passed to `runtime.instantiate` and `pool.addModel` are validated: a model may import only the engine memory and the supported math functions, and may not define memories, mutable globals, tables, element or data segments, start functions or extended constant initializers.

A precompiled `WebAssembly.Module` is **trusted input** and cannot be checked: pass bytes, or modules compiled from validated bytes. Run untrusted model code in workers with resource limits. Loader calls on the main thread are synchronous and cannot be aborted.

### The command line in Node

`js/simulate.mjs` writes the CSV of `sbmlsim-core simulate` byte for byte, with the runtime of `$SBMLSIM_CORE_RUNTIME`, else `js/runtime`:

```bash
node js/simulate.mjs crates/host/tests/decay-model crates/host/tests/decay-model/request.json [-o out.csv]
```

### A stepper

`instance.stepper({ settings, changes, seed })` advances a model one interval at a time. Its members are those of the python stepper in camelCase; [Python](python.md#a-stepper) has the semantics and [Rust](rust.md#a-stepper) the events across intervals.

| argument | what it is |
|---|---|
| `settings` | the integrator settings of `simulation/1`, omitted fields at their defaults |
| `changes` | pre-initialization values: an object, a `Map` or id-value pairs |
| `seed` | a number or `BigInt` in `[0, 2^64)`, required by a model with [draws of distrib](simulating.md#draws-of-distrib) |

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
- An instance holds at most `MAX_STEPPERS` (65536) steppers. A refused call, also for lack of memory, is an `EngineError` of kind `request` and changes nothing; a trap poisons the instance.
- Steppers agree with the native engine of the python wheel within the integration tolerances, not to the bit.
- An engine without stepper exports raises an `UnsupportedError`.

### Prepared simulations

Prepare a fixed request once and run it with a vector of finite values per run. `varying` lists the pre-initialization ids in vector order, concentration ids such as `[A]` included.

```javascript
const plan = instance.prepare(request, { varying: ["k", "y"] });
try {
  const result = instance.simulatePrepared(plan, [0.5, 2]);
  // result.values is an owned Float64Array, as with simulate().
} finally {
  plan.close();
}
```

- `plan.nValues` is the vector length. A plan belongs to its instance, cannot be transferred and refuses use after `close()`. An instance holds at most 32 live plans.
- A wrong vector length or non-finite values leave the instance usable; a trap poisons it.
- `instance.simulatePrepared(plan, values, point)` runs the point `point` of a batch (default 0) with its [child seed](simulating.md#draws-of-distrib): the replicates of a [stochastic simulation](stochastic.md), the draws of distrib of a population.
- An engine without the prepared exports raises an `UnsupportedError` in `prepare()`.

The pool offers the same asynchronously:

```javascript
const plan = await pool.prepare("model-key", request, { varying: ["k"] });
try {
  const result = await pool.simulatePrepared(plan, [0.5], { signal });
} finally {
  plan.close();
}
```

The option `point` (default 0) is the point of the loader: `pool.simulatePrepared(plan, [0.5], { point: 3 })`.

Closing a plan rejects its queued jobs; removing its model or closing the pool invalidates it. Vectors go through the limits, cancellation and deadlines of [the pool](#the-worker-pool).

## The compiler

```js
import { createCompiler } from "./js/compile.mjs";

// compilerWasm: a WebAssembly.Module or the bytes of compiler.wasm
const compiler = await createCompiler({ compiler: compilerWasm });
const { wasm, description } = compiler.compile(sbmlText);
const instance = await runtime.instantiate(wasm, description);
```

`compiler.wasm` is the compiler of the command line built for WebAssembly: it gives the `model.wasm` and `model.json` of `sbmlsim-core compile` byte for byte and imports nothing from its host. `sbmlsim-core runtime -o DIR` writes it next to the runtime.

`compiler.compile(sbml, options)` is synchronous and returns `{ wasm, description }`; compile a large model in a worker. The options are those of [compiling](compiling.md):

| option | default | what it does |
|---|---|---|
| `optimize` | `true` | `false` skips the optimizer: same results, larger module |
| `jacobian` | `"auto"` | `"auto"`, `"difference-quotient"` or `"analytic"` |
| `parameterJacobian` | `true` | `false` omits analytic parameter derivatives; sensitivities then use numerical ones |
| `driven` | `[]` | species to drive, as `sbmlsim-core compile --driven` ([the batched kernel](#the-batched-kernel)); `description.driven` and `description.t_ref` give the indices |

- A refused document raises a `CompileError`.
- `compiler.module` is the compiled module, from which a worker creates its own compiler.
- `compiler.compileKernel(sbml, { driven })` compiles [the batched kernel](#the-batched-kernel).
- Every analysis is a cargo feature of `sbmlsim-wasm`, all on by default; `cargo build -p sbmlsim-wasm --no-default-features` builds the compiler alone.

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

`compiler.compileKernel(sbml, { driven = [] })` compiles the [batched kernel](compiling.md#a-batched-kernel) (`kernel/2`): the model and its RODAS4 integrator in one module which advances any number of points per call. It gives the `kernel.wasm` and `kernel.json` of `sbmlsim-core compile --kernel`. A model with events, delays or algebraic rules, or a species it cannot drive, raises a `CompileError`.

**Driven species.** A driven species follows `X__value + X__slope * (t - driven__t_ref)`, and the state `X__exchange` accumulates the amount the model gave to it. Before each `advance` the caller writes the path of every point into the parameters at the indices `value` and `slope` of `description.model.driven` and `description.model.t_ref`, and 0 into the `exchange` states. `init` sets `X__value` to the initial value (where NaN) and `X__slope` and `driven__t_ref` to 0.

`instantiateKernel({ wasm, mathlib, memory })` returns `{ module, memory, init, advance, assign }`. The arguments are byte offsets into `memory`, multiples of 8, of `f64` arrays holding the points one after the other:

| array | values per point |
|---|---|
| parameters | `description.parameter_ids` |
| state | `description.state_ids` |
| control | `t`, `h`, `done`, `failed` |
| counts | the counts of the integrator |
| context | `t1`, `rtol`, `atol`, `h_min`, `attempts` |
| scratch | `description.scratch_per_point` |

- `init` takes a NaN parameter as not given and writes parameters and states.
- `advance` steps every point neither done nor failed and returns the number of failed points.
- `assign` writes the assignment rule targets (`description.assigned_ids`) into the parameters.
- All three return -1 and write nothing for invalid arguments. The module also exports `KERNEL_CONTRACT`.

## The worker pool

`pool.mjs` runs simulations on workers, each with its own runtime, so a page stays responsive and the points of a scan run in parallel:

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
| `createPool(options)` | a Promise of the pool. `engine`, `mathlib`: modules or bytes; `workers`: the most workers (`defaultWorkers()`: the logical processors but one, 1 to 8); `createWorker(url)` (default a module Web Worker); `workerUrl` (`WORKER_URL`, `worker.mjs` next to `pool.mjs`); limits below |
| `pool.addModel(key, model, description)` | a Promise; a module or `model.wasm` bytes, and `model.json` text or object |
| `pool.removeModel(key)` | removes a model, returns whether it existed; refused while its requests are queued or running |
| `pool.hasModel(key)` | whether `key` is registered |
| `pool.simulate(key, request, options?)` | a Promise of `{ columns, nRows, values }`; options `signal`, `deadlineMs`, `hardAbort` |
| `pool.prepare(key, request, { varying })`, `pool.simulatePrepared(plan, values, options?)` | [prepared simulations](#prepared-simulations) |
| `pool.close()` | terminates the workers, rejects every queued and running request |
| `pool.size`, `pool.modules` | the most workers, the compiled runtime |
| `pool.maxMemoryPages`, `pool.maxTotalMemoryBytes` | the effective memory limits |

Requests run in order, one at a time per worker; results are bitwise those of the main thread.

- An aborted request is rejected with exactly its `signal`'s reason. A queued request never runs; a running one finishes and is discarded, unless `hardAbort: true` replaces the worker.
- An `EngineError` rejects only its request; a crashed worker rejects its request and is replaced.

| option | default | policy |
| --- | --- | --- |
| `deadlineMs` | `30000` | from dispatch, covering worker startup, instantiation and simulation; a timeout rejects with a `DeadlineError` (`name` `TimeoutError`) and replaces the worker; `0` disables it |
| `hardAbort` | `false` | replace a running worker when its signal aborts |
| `maxWorkers` | `32` | the largest `workers` option |
| `maxQueuedJobs` | `1024` | waiting jobs |
| `maxQueuedBytes` | 64 MiB | UTF-8 request bytes waiting |
| `maxModelBytes` | 128 MiB | registered model bytes plus descriptions (precompiled modules: descriptions only) |
| `maxModels` | `128` | registered models |
| `maxWorkerModels` | `8` | retained instances per worker, least recently used evicted |
| `maxTotalMemoryBytes` | 2 GiB | engine memory across `workers * min(maxWorkerModels, maxModels)` instances |
| `maxMemoryPages` | from the aggregate budget | per-instance memory in 64 KiB pages; must not exceed the aggregate budget |
| `maxModuleBytes` | 32 MiB | each module before compilation |
| `maxDescriptionBytes` | 16 MiB | UTF-8 JSON per description |
| `maxRequestBytes` | 16 MiB | UTF-8 JSON per request |

The defaults give each instance 32 MiB; for larger instances lower `workers` or `maxWorkerModels`, or raise `maxTotalMemoryBytes` (up to 4 GiB per instance). The budget covers engine memory only, not the process RSS.

In Node pass a worker thread through `createWorker`:

```js
import { Worker } from "node:worker_threads";
const pool = await createPool({
  engine,
  mathlib,
  createWorker: (url) => new Worker(url),
});
```

## Draw a figure

`plot.mjs` loads `plot.wasm`, renders a `figure/1` spec to SVG, gives its geometry and picks the data point under a pointer, synchronously. A prepared figure picks without parsing the spec again:

```js
import { loadPlot } from "sbmlsim-core/plot";

const plot = await loadPlot(new URL("./plot.wasm", import.meta.url));
const svg = plot.render(spec);
const figure = plot.prepare(spec);
canvas.onpointermove = (e) => show(figure.pick(e.offsetX, e.offsetY));
figure.dispose();
```

- A column is an array of numbers and `null` (a gap), or `{"f64": "<base64>"}` ([Encoded columns](plot.md#encoded-columns)); every function takes both. `columnValues(column)` gives a `Float64Array`, a gap as NaN.
- `plot.colors({ scale, values, missing })` gives the `#rrggbb` fill of each value of a `polygons` element.
- A refused spec raises a `PlotError`. The contract is on [Figures](plot.md).

### Interactive figures

`figure.mjs` draws a spec into a container, replacing an SVG already there, and makes it interactive with the DOM alone, also from `file://`:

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

`attachFigure(container, plot, spec, options = {})` returns a `FigureHandle`. The options `readout`, `select` and `toggle` enable the tooltip, click selection and legend toggles; `format(value, unit)` replaces the default text (4 significant digits and the unit). `update(spec)` leaves the figure unchanged on a refused spec, and only recolours when just the `values` or `scale` of `polygons` elements differ.

Behaviour (classes and attributes: [Figures](plot.md#semantic-classes-of-the-svg)):

- **Legend.** An entry is a toggle button (click, Enter or Space; `aria-pressed`) which hides its group; Shift+Enter selects it.
- **Selection.** A click on a point or curve selects its group and dims the others; another click or Escape clears it.
- **Read-out.** A tooltip (`role="status"`) shows the point under the pointer, never of a hidden group, announced (`aria-live="polite"`) on click only.
- **State.** The classes `sbmlsim-hidden`, `sbmlsim-selected` and `sbmlsim-dimmed` go on the `[data-element]` groups, styled by an injected stylesheet (`#sbmlsim-figure-style`).
- **Pick.** The polygons of a `pickable` element are buttons (`aria-label` their id); a click, Enter or Space dispatches the bubbling `sbmlsim-pick` event with `{ element, polygon, index }`.

### Static reports

`hydrateFigures` (`hydrate.mjs`) is the page script of a static report. Every `<figure data-figure="KEY">` holds the static SVG and a child `<script type="application/json" data-figure-spec="KEY">` with its spec (`</` written as `<\/`):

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

A large spec may live beside the page (`data-figure-spec-src="URL"`), a classic script calling `sbmlsimCore.figureSpec`; it loads when the figure comes within 600 px of the viewport:

```html
<figure data-figure="dose" data-figure-spec-src="dose.spec.js">
  <svg class="sbmlsim-figure">...</svg>
</figure>
```

```js
// dose.spec.js
sbmlsimCore.figureSpec(document.currentScript, { "contract": "figure/1", ... });
```

- `hydrateFigures(root = document, options = {})` returns a promise of the handles of the figures with an inline spec (which wins); the others attach later.
- `options.wasm` is anything `loadPlot` takes, `options.plot` a `Plot` to reuse.
- A spec which fails to load, parse or render keeps the static SVG, with one `console.warn`.
- An attached figure gets `data-hydrated`, so a second call does nothing.

`sbmlsim_core.web.figure_script()` in Python writes this script with `plot.wasm` embedded; it works from `file://`.

## PEtab problems

`petab.mjs` evaluates and fits a [PEtab v2](petab.md) problem in a page with the results of `sbmlsim-core petab`: the YAML file, the tables and the SBML go in as text or bytes.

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
| `openPetab({ compiler, runtime, files, yaml, options })` | the problem from its files (an object or `Map` of names to text or bytes), simulated with a `runtime` or a `pool`. `yaml` names the YAML file (default: the one `.yaml` or `.yml`). `options`: `relativeTolerance`, `absoluteTolerance`, `dataAtChange` (`"after"`, `"before"`), `extension` (`"read"`, `"ignore"`, see [the extension of sbmlsim](petab.md#the-extension-of-sbmlsim)). Raises a `PetabError` |
| `models`, `parameters`, `nominal`, `lower`, `upper` | model ids, estimated parameter ids (the order of a point), nominal values and bounds |
| `nSimulations`, `nMeasurements` | simulations per evaluation, measurements |
| `requests(x)` | `[{ model, request }]` at a point |
| `simulations(x, { signal })` | `[{ model, request, result }]`; a failed `result` is `{ error, kind }` |
| `evaluate(x, { simulations, signal })` | `llh`, `chi2`, `logPrior`, `logPriors`, `unnormLogPosterior`, `simulated` and `sigma` (per measurement), `failures` (`[{ simulation, message }]`), `simulationTable` (text) |
| `evaluateSimulations(x, simulations)` | the same, synchronous |
| `fit(options)` | [the fit of a problem](#the-fit-of-a-problem) |
| `profile(x, options)`, `fisher(x, options)`, `sensitivity(options)`, `predict(x, { points })` | [the analyses at a point](petab.md#analyses-at-a-point), the inputs of `createFitPlots` |
| `sample(x, options)` | [the sampling of the posterior](#the-sampling-of-the-posterior) |
| `predictEnsemble(members, options)` | [the prediction bands of an ensemble](#the-prediction-bands-of-an-ensemble) |
| `select(options)` | [the selection of a model](#selecting-a-model) among candidates |
| `drawStarts(count, { seed, sampling })` | points drawn uniformly in the search space or from the priors (`sampling: "prior"`), the [starts](petab.md#starts) of python and the command line to the bit |
| `identity` | the `digest` of the files, the `engine` and the `parameters`, which a [store of results](#a-store-of-results) names |
| `close()` | drops the problem |

A point `x` defaults to the nominal values. A failed simulation gives `NaN` measurements and `llh`; a log prior outside its support is `-Infinity`. A pool runs the simulations in parallel; use one to fit.

### The fit of a problem

`fit` gives the maximum likelihood (or, with priors, maximum a posteriori) estimate with the optimizer of `sbmlsim-core petab --fit`:

```js
const fit = await problem.fit(); // from the nominal values, as `sbmlsim-core petab --fit`
fit.x;          // the values of the estimated parameters at the optimum (Float64Array)
fit.objective;  // the negative log-likelihood there (the negative log posterior with priors)

const best = await problem.fit({
  starts: 8, seed: 1,             // the nominal values and 7 points drawn in the box
  sampling: "prior",               // drawn from the priors of the parameters instead
  maxIterations: 200,
  signal: controller.signal,       // stops every fit at its next step, with its best point
  onStep: ({ start, step, simulations, seconds }) => {},
});
best.runs;      // every fit, in the order of the starts; `best` is the one of the lowest objective

const relative = await problem.fit({ hierarchical: true }); // offsets, scalings, sigmas in closed form
relative.innerParameters; // their ids; `relative.x` holds them at their optimum, among the others
```

| option | what it is |
| --- | --- |
| `starts` | start points, or their number: the nominal values plus `starts - 1` points of `drawStarts` with `seed` and `sampling`; default the nominal values |
| `sampling` | how the starts are drawn: `"uniform"` in the search space (`log10` for positive bounds, the default) or `"prior"` from the priors of the parameters truncated at the bounds, uniform for a parameter without one; `START_SAMPLINGS` lists them. The same seed draws the starts of python and of the command line; since 0.81.0 a page draws them in `compiler.wasm`, so the uniform starts of a seed differ from those of earlier versions |
| `algorithm` | an [optimizer](fitting.md#the-optimizer) by its camel case name, `"trustRegion"` (default), `"levenbergMarquardt"`, `"lbfgsb"`, `"nelderMead"`, `"cmaEs"`, ..., or a block of it with camel case options (`{ differentialEvolution: { seed, population, f, cr, polish } }`, `{ tnc: { maxCgIterations: 20 } }`); `FIT_METHODS` of `fitproblem.mjs` lists them. Start `k` draws from run `k` of the seed; a generation of a population is one step, simulated in parallel on the pool |
| `maxIterations`, `maxEvaluations`, `gradientTolerance`, `stepTolerance`, `costTolerance` | stopping rules, refused where the optimizer ignores them; `maxIterations` 100, tolerances default to the integrator's relative tolerance, at least `1e-8` ([the fit](petab.md#the-fit)); `costTolerance` is relative to the misfit of the data, as on the batch ([the cost tolerance of a likelihood](fitting.md#the-cost-tolerance-of-a-likelihood)) |
| `maxSeconds`, `signal` | stop at the next step with the best point (`status` `UserRequested`) |
| `onStep` | called after every step with `start`, `step`, `simulations`, `seconds` |
| `hessian` | the model of the trust region, `"gaussNewton"` or `"bfgs"`, the `hessian` of [the optimizer](fitting.md#the-optimizer); `"bfgs"` by default for a hierarchical fit, `"gaussNewton"` otherwise ([the model of the trust region](petab.md#the-model-of-the-trust-region)) |
| `subproblem` | how the trust region solves the subproblem of a step, `"exact"` or `"twoDimensional"`, the `subproblem` of [the optimizer](fitting.md#the-optimizer); `"twoDimensional"` by default with the Gauss-Newton model, `"exact"` with the BFGS one ([the subproblem of the trust region](fitting.md#the-subproblem-of-the-trust-region)) |
| `jacobian` | `"auto"` and `"differenceQuotient"` use forward differences. `"sensitivities"` integrates derivatives with the states in one run per condition and Jacobian. |
| `hierarchical` | `true` fits hierarchically, as `sbmlsim-core petab --fit --hierarchical`: the offsets, scalings and sigmas the problem marks (column `parameterType`) are solved in closed form at every evaluation and the optimizer searches the other parameters, see [hierarchical optimization](petab.md#hierarchical-optimization). The inner values of a start are ignored, and the inner parameters of the answer are the ones of the evaluation the fit ended at |

The answer carries `x` (every estimated parameter, the inner ones of a hierarchical fit at their optimum, whose ids are `innerParameters`, empty otherwise), `objective`, `cost` (objective plus the `offset` of [the fit](petab.md#the-fit)), `iterations`, `evaluations`, `jacobians`, `status` ([the answer](fitting.md#the-answer)), `simulations`, `start`, `seconds` and `runs`. The page yields between steps, so it stays responsive. On a pool, the simulations of all starts, of the analyses and of every other caller of the pool together stay within its `maxQueuedJobs`.

Use `openPetab({ ...input, options: { parameterJacobian: true } })` to compile analytic parameter derivatives for sensitivity runs. By default CVODES uses numerical parameter derivatives. The loader and workers return `table.sensitivities.parameters` in request order and `table.sensitivities.values` as a flat `Float64Array` in row, column, target order. For `n` table entries and `k` targets the numeric payload is `8 * n * (1 + k)` bytes. A failed sensitivity integration or nonfinite derivative at a finite residual triggers forward differences for that Jacobian. Unsupported models raise an error.

### The analyses of a problem

The [analyses at a point](petab.md#analyses-at-a-point) run in `compiler.wasm` with their simulations on the engine of the page:

```js
const profiles = await problem.profile(fit.x, { parameters: ["k1"], maxPoints: 30, onPoint, signal });
const fisher = await problem.fisher(fit.x); // central differences, standardErrors, correlation, intervals
const sobol = await problem.sensitivity({ samples: 512, observables: ["obs_a"], onProgress, signal });
const curves = await problem.predict(fit.x, { points: 200 });
const { profiles: profilesPlot, correlation, sensitivity } = createFitPlots({ plot });
plot.render(profilesPlot(profiles));
```

`profile` takes the settings of the walk in camelCase (`alpha`, `degreesOfFreedom`, `initialStep`, `minStep`, `maxStep`, `stepFactor`, `maxCostFraction`, `maxPoints`, `flatness`, `reoptimize`) and `optimizer`, the settings of `fit`; `onPoint` gets every walked point with `scansDone` of `scans`. `sensitivity` takes `method` (`"sobol"`, `"morris"`), `samples`, `levels`, `seed`, `objective`, `observables`, `confLevel` and `resamples`; `onProgress` gets `done` of `total` points. An aborted `signal` rejects with its reason. Sobol outputs include bootstrap standard deviations `S1Sd` and `STSd`. For an observable the variance-weighted index is recomputed for each joint bootstrap draw before taking the sample standard deviation. The keys of the answers are in camelCase (`standardErrors`, `S1Conf`, `muStar`) and their numbers `Float64Array`s.

### The sampling of the posterior

`sample` samples the [posterior by Markov chain Monte Carlo](mcmc.md) with the samplers of `sbmlsim-mcmc` in `compiler.wasm`; every batch of points is simulated on the engine of the problem, on a pool next to each other:

```js
const sampled = await problem.sample(fit.x, {
  method: "parallelTempering",        // SAMPLE_METHODS: adaptiveMetropolis, parallelTempering, adaptiveParallelTempering, ensemble, nuts
  samples: 5000, seed: 1,
  proposal: { cov0: 1e-3 },           // the adaptive proposal of the Metropolis chains
  tempering: { chains: 4, betaInit: "exponentialDecay" },
  onProgress: ({ iterations, evaluations, acceptance, x, logPosterior }) => {},
  signal: controller.signal,          // stops at the next batch, with the samples so far
});
sampled.chains[0].values;             // the samples of the posterior chain, a Float64Array per sample
sampled.diagnostics;                  // burnIn, converged, autocorrelation, ess
```

| option | what it is |
| --- | --- |
| `x` | the start, the nominal values without, or several starts (an array of points) |
| `method`, `samples`, `seed`, `zscore`, `maxSeconds` | the sampler (`"adaptiveMetropolis"`), its iterations (1000), its seed (0), the threshold of the Geweke test of the burn-in (2) and the time it may take |
| `proposal` | `decayConstant`, `thresholdSample`, `regFactor`, `cov0` (a number or a matrix), `targetAcceptanceRate` |
| `tempering` | `chains`, `betas`, `betaInit` (`"betaDecay"`, `"exponentialDecay"`), `alpha`, `maxTemp`, `exponent`, `eta`, `nu`, `temperLogPosterior` |
| `ensemble` | `walkers`, `stretch`, `ball` |
| `nuts` | `chains`, `tune`, `maxDepth`, `targetAccept`, `massMatrix` (`"dense"`, `"diagonal"`) of the No-U-Turn sampler |
| `onProgress` | called after every batch with `iterations`, `evaluations`, `seconds`, and the `acceptance`, the point `x` and the `logPosterior` of every chain |
| `signal` | stops the sampling at its next batch; the answer has the samples of the iterations it completed and `stopped` |

A batch is the points a sampler moves at once, one per chain of a Metropolis sampler, a tempering or the No-U-Turn sampler and half of the walkers of an ensemble, so a pool helps a sampling only as far as its batches fill it: give the adaptive Metropolis sampler several starts, a tempering several `chains`, and an ensemble at least twice as many `walkers` as the pool has workers (see [using the pool](mcmc.md#in-a-page)).

The answer has the `chains` (each with `x` and `values`, a `Float64Array` per sample, `logPosterior`, `logPrior`, `beta` and `acceptance`), `swapRates`, `iterations`, `evaluations`, `stopped`, `diagnostics`, the `settings` with their defaults and `seconds`.

`method: "nuts"` samples with the [No-U-Turn sampler](mcmc.md#the-samplers) on the gradient of the log posterior: the simulations of its batches (the next leapfrog step of every chain) carry the forward sensitivities of the estimated parameters, which the engine of the problem integrates on the loader and on the workers of a pool alike, with the analytic `df/dp` for a problem opened with `parameterJacobian`. Its answer also has `nuts`: the iterations `tuned`, and per chain the `divergences`, the `stepSize` and the `gradients`.

A page samples the chains of `sbmlsim-core petab --sample request.json --browser`, which simulates on `engine.wasm` as well, to the bit.

### The prediction bands of an ensemble

`predictEnsemble` gives the [prediction bands of an ensemble](petab.md#prediction-bands-of-an-ensemble): the prediction of every member simulated on the engine of the problem, a batch at a time on the workers of a pool, and summarized in `compiler.wasm`. `ensembleFromSample`, `ensembleFromProfiles` and `ensembleFromRuns` of `sbmlsim-core/petab` give the members of the answers of `sample`, `profile` and `fit`:

```js
import { ensembleFromSample } from "sbmlsim-core/petab";

const sampled = await problem.sample(fit.x, { samples: 10000, seed: 1 });
const members = ensembleFromSample(sampled, { burnIn: 1000, thin: 10 }); // the values of the samples
const bands = await problem.predictEnsemble(members, {
  levels: [0.68, 0.95],               // a band per level (these by default)
  quantiles: [0.1, 0.9],              // further quantiles (none by default)
  noise: true,                        // the bands of the observation as well
  onProgress: ({ done, total }) => {}, // after every batch of members
  signal: controller.signal,
});
const { predictionBands } = createFitPlots({ plot });
plot.render(predictionBands({ ...bands, measurements }));
```

The options are `levels`, `quantiles`, `weights` (one per member), `noise`, `points` (200 times a curve), `batch` (1024 simulations at a time), `onProgress` and `signal`; an aborted `signal` rejects with its reason. The answer has the `parameters`, the number of `members`, the `failures` (`[{ member, message }]`), `weighted`, `levels`, `quantiles`, `seconds` and the `curves`, each with `observable`, `experiment`, `simulation`, `distribution`, `time` and the summaries `prediction` and `observation` (`null` without `noise`), each with `median`, `mean`, `std`, `bands` (`[{ level, lower, upper }]`) and `quantiles`, every series a `Float64Array`. A page gives the bands of `sbmlsim-core petab --ensemble request.json --browser` to the bit.

### Selecting a model

`select` selects a model among candidates which estimate different parameters, as petab-select does ([Model selection](selection.md)): the search of `sbmlsim-petab` in `compiler.wasm` fits every candidate of a step by a multistart and compares them by an information criterion; the simulations of every start of every candidate of a step are asked for at once and run on a pool next to each other:

```js
const answer = await problem.select({
  space: modelSpaceTsv,               // the text of model_space.tsv, or [{ id, parameters: { k3: [0, "estimate"] } }]
  method: "forward",                  // SELECT_METHODS: forward, backward, lateral, bruteForce, famos
  criterion: "AIC",                   // SELECT_CRITERIA: AIC, AICc, BIC
  starts: 10, seed: 1,                // the fit of every candidate
  maxIterations: 200,                 // and the settings of its optimizer, as the ones of fit
  onProgress: ({ step, candidates, fitted, simulations, seconds }) => {},
  signal: controller.signal,          // rejects at the next ask
});
answer.selected;                      // the id of the model selected, "M1_3-000"
answer.ranking;                       // the candidates by the criterion: id, criterion, delta, weight
```

| option | what it is |
| --- | --- |
| `space` | the model space: the text of a table `model_space.tsv` of petab-select, or subspaces `{ id, parameters }`, each parameter with its values, numbers or `"estimate"` |
| `method`, `criterion` | the search (`"forward"`) and the criterion (`"AIC"`) |
| `start`, `threshold`, `maxSteps`, `maxModels` | the model a stepwise search starts at, the id of a model of the space or a model of petab-select as an object (`{ model_subspace_id, parameters, criteria }`, its YAML), how much a step must lower the criterion (0), the most steps, the most models of a step (1024) |
| `famos` | the settings of FAMoS: `swapParameterSets`, `criticalParameterSets`, `methodScheme` (`[{ previousMethods, nextMethod }]` of `FAMOS_METHODS`), `nReattempts`, `consecutiveLaterals` |
| `hierarchical` | fits every candidate hierarchically (`false`): the offsets, scalings and sigmas the problem marks solved in closed form, as [`fit`](#the-fit-of-a-problem) with `hierarchical` |
| `problems` | the problems the subspaces name (`model_subspace_petab_yaml`) by those names, `{ "other.yaml": otherProblem }`, opened by the same compiler; their simulations run on their own pools next to each other |
| `starts`, `seed`, `sampling` | the starts of the fit of a candidate (5): its nominal values and points drawn with the seed (0), uniformly in the space of the fit (`"uniform"`) or from the priors (`"prior"`), as the [starts](petab.md#starts) of `fit` |
| `algorithm`, `maxIterations`, `maxEvaluations`, `gradientTolerance`, `stepTolerance`, `costTolerance` | the optimizer of a fit, as the options of [`fit`](#the-fit-of-a-problem) |
| `onProgress` | called after the simulations of every ask with the `step`, its `method`, its `candidates`, the candidates `fitted` before it, the `simulations` so far and `seconds` |
| `signal` | rejects with its reason at the next ask |

The answer is the one of `select/1` in camel case: the `candidates` in the order of the search (each with `id`, `problem`, `parameters`, `estimated`, `innerParameters`, `x`, `objective`, `nEstimated`, `nMeasurements`, `nPriors`, `criteria` with `AIC`, `AICc` and `BIC`, and its `runs`), the `steps` with their `method`, the `ranking` with the Akaike `weight` of every candidate, `selected`, `stop` (`"noImprovement"`, `"noCandidates"`, `"exhausted"`, `"maxSteps"`, `"maxModels"`, `"failed"`), `hierarchical`, the `fit` and `seconds`; a [store of results](#a-store-of-results) keeps it as the kind `select`. A page selects the model of `sbmlsim-core petab --select request.json --browser`, which simulates on `engine.wasm` as well, with its fits to the tolerance of the optimizer ([Model selection](selection.md#in-a-page)).

### A store of results

`sbmlsim-core/results` (the global `sbmlsimCore` of the inline build as well) writes and reads a [store of results](petab.md#storing-the-results) (`results/1`), the one python and Rust read and write:

```js
import { loadResults, saveResults } from "sbmlsim-core/results";

const text = saveResults({
  problem,                                         // or its `identity`
  entries: [
    { kind: "fit", value: fit },                   // the answer of `fit` as it is
    { kind: "sample", name: "prior starts", value: sampled },
    { kind: "notes", value: { bands: Float64Array.of(1, 2), text: "any value of JSON" } },
  ],
});
const store = loadResults(text, { problem });      // `{ contract, problem, entries, warnings }`
store.entries[0].value;                            // the fit again, every double to the bit
```

An entry of `fit`, `profile`, `sample`, `ensemble` (of `predictEnsemble`) or `select` reads back as the answer of that method (camelCase keys, `Float64Array`s); one of any other kind as it was written, its typed arrays and arrays of them as `Float64Array`s. With a `problem`, a store of another problem is refused with a `ResultsError` unless `check` is `false`; a store of another version of the engine is read with a text in `warnings`.

### A problem evaluated in this page

Below, A converts into B (`k1`) and back (`k2`); A starts at 1, one unit is dosed at time 5, and both are measured twelve times with noise 0.04 at the nominal `k1 = 0.6`, `k2 = 0.25`. The slider evaluates the problem at a new `k1`; **fit k1 and k2** [fits](#the-fit-of-a-problem) both.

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

The thin lines are the residuals which `chi2` sums. The problem is the files of `docs/demo/conversion/`:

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

`stats.mjs` gives a page every function of `sbmlsim_core.stats` ([Statistics](stats.md)) with the bits of python, including scipy's `normCdf`, `normPpf`, `tCdf`, `tPpf`, `chi2Cdf`, `chi2Ppf`, `erf` and `gamma`. Arguments broadcast as in numpy.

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

`createStats({ compiler })` and every function are synchronous. These conventions hold for every analysis module:

- **Names.** Python names in camelCase (`quantile_ci` is `quantileCi`); constants are members (`stats.EPS`).
- **Arguments.** Required arguments are positional; optional ones are keys of an options object: `stats.unitPoints(2, 64, { design: "lhs", seed: 7 })`. `undefined` or `null` takes the python default. An unknown option, missing argument or wrong type is a `TypeError`.
- **Arrays.** Arrays or typed arrays of numbers; nesting gives numpy dimensions, a matrix is an array of rows. Booleans may be numbers.
- **Integers.** A number or `BigInt`; outside `i64` (`u64` for a seed) is a `RangeError`.
- **Results.** A vector is a `Float64Array`, a matrix an array of rows, a tuple an array, a dictionary an object with camelCase keys, `None` is `null`.
- **Errors.** A `StatsError` with the python message and `kind` (`ValueError`, `OverflowError`, `ZeroDivisionError`, `IndexError`).

## The sensitivity analysis and the chaos expansion

`sensitivity.mjs` and `chaos.mjs` give a page the [global sensitivity analysis](sensitivity.md) and the [polynomial chaos expansion](sensitivity.md#polynomial-chaos) of python.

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

- The conventions are those of [the statistics](#the-statistics); errors are `SensitivityError` or `ChaosError`.
- A design without a seed is not scrambled. There is no `threads` option.
- A large chaos basis takes seconds; fit it in a worker.

## Summaries of a sample

`summary.mjs` summarizes a sample of a population panel, with the bits of `box_stats` and `histogram` of `sbmlsim.sensitivity.plots`:

| function | what it gives |
|---|---|
| `boxStats(values, whis = 1.5)` | the box of the mark `box` |
| `histogram(values, bins = 20)` | the bins of the mark `histogram` |

The module also exports `percentile`, `WHISKERS` and `DEFAULT_BINS`.

## The panel endpoint

[sbmlsim](https://matthiaskoenig.github.io/sbmlsim/) declares the interactive panels of a model and serves them with `python -m sbmlsim.serve`; the [sbmlsim-web](https://matthiaskoenig.github.io/sbmlsim-web/) components `<sbmlsim-panel>` and `<sbmlsim-app>` draw them. `panels.mjs` answers the same routes inside a page from an exported bundle, so an app of panels is a static page.

```js
import { createPanelEndpoint } from "./sbmlsim-core/panels.mjs";

const endpoint = createPanelEndpoint({ bundle: "./bundles/glimepiride/bundle.json" });
// a Response, as fetch gives it
const response = await endpoint("local:glimepiride/api/models/glimepiride/app", {});
```

`createPanelEndpoint(options)` returns a function with the signature of `fetch`. It loads lazily: the bundle and runtime at the first request, a model at its first simulation.

| option | what it is |
|---|---|
| `bundle` | the URL of `bundle.json` |
| `runtime` | `{ engine, mathlib }`: URLs, modules or bytes; default `./runtime/` next to `panels.mjs` |
| `workers`, `createWorker` | as for [the worker pool](#the-worker-pool) |
| `pool` | a pool to use instead of an own one, e.g. shared by several bundles; the endpoint still loads `runtime.mathlib` for the prediction bands of a run with fitted noise |
| `fetch` | loads the files, default `globalThis.fetch` |
| `maxRunBytes` | byte budget of the run cache, default `MAX_RUN_BYTES` (64 MiB) |
| `maxRunEntries` | the most cached runs, default `128` |
| `maxInflightRuns` | the most runs simulating at once, default `32`; the rest wait in order |
| `maxQueuedSimulations` | the most simulations the endpoints of one pool queue in it, default `MAX_QUEUED_SIMULATIONS` (256), at most the pool's `maxQueuedJobs` |
| `deadlineMs` | the deadline per simulation, `0` for none, default the pool's. The header `X-Sbmlsim-Deadline-Ms` (`DEADLINE_HEADER`, an integer from 0 to 2147483647, else a 422) sets it per request. A simulation past it is a failed point and its run is not cached |
| `onError` | called with `{ status, detail, url }` of every answer of status 500 or more; default `console.error`, `null` for none |

`endpoint.close()` terminates the workers of its own pool. Other exports: `CORE_VERSION`, `ENGINE`, `BUNDLE_CONTRACT`, `PANEL_CONTRACT`, `POPULATION_CONTRACT`, `POPULATION_RESULT_CONTRACT`, `MAX_RUN_BYTES`, `MAX_ID`, `MAX_DRAWS`, `MAX_GRID`, `MAX_POPULATION_SIMULATIONS`, `MAX_QUEUED_SIMULATIONS`, `DEADLINE_HEADER`, `knobValues(knob, n)`, `canonicalJson(value)`, `sha256Hex(text)`.

### The routes

The path is read from `/api/` on, so any prefix works. The query `variant` is a key of the bundle's `answers`, by default its `variant`. Routes under `/api/models/{model}`:

| route | answer |
|---|---|
| `GET /app[?variant=V]` | the app (`app/1`), a 404 for a model without one |
| `GET /panels/{panel}[?variant=V]` | the declaration of the panel (`panel/1`) |
| `GET /panels/{panel}/data[?variant=V]` | the study data of the panel (`paneldata/1`) |
| `POST /panels/{panel}/simulate` | body `{ values?, grid?, variant?, draws? }`, answer `panel/1` |
| `GET /maps/{map}[?variant=V]` | the declaration of a map panel (`mappanel/1`) |
| `POST /maps/{map}/simulate` | body `{ values?, variant? }`, answer `panel/1` of one point |
| `GET /figures/{figure}[?variant=V]` | the declaration of a live figure (`livefigure/2`) |
| `POST /figures/{figure}/simulate` | body `{ values?, variant? }`, answer `livefigure/2` |
| `GET /populations/{id}[?variant=V]` | the declaration of a population panel (`populationpanel/1`) |
| `POST /populations/{id}/simulate` | body `{ values?, scan, variant? }`, answer `populationresult/1` |

#### A panel simulation

A 422 refuses an undeclared knob, a value out of bounds or not among the choices, a grid of fewer than 1 or more points than the declared `limits`, or grid points of a choice knob which are not its choices.

The grid knobs span the product of their values, the first declared knob slowest. A range knob of `n` points runs `min`, `(min * (n - 1 - i) + max * i) / (n - 1)` for `i` from 1 to `n - 2`, and `max`; a choice knob runs its choices. Grid points may be given as values, e.g. `{"grid": {"crcl": [110, 45, 10]}}`, each valid and unique. Other knobs take their value or default.

Each point is one `simulation/1` request; a knob sets its target (value times `factor` plus `offset`) and its parameter. The answer:

| field | what it holds |
|---|---|
| `contract` | `"panel/2"` |
| `spec_hash` | sha256 of the canonical JSON of the resolved request (model, panel, variant, declaration, SBML hash, knob values, grid, draws, engine, settings); not the service's hash |
| `x` | the times, in `units.x` |
| `dims` | one axis per grid knob: `{ id, label, unit, values }` |
| `curves` | per curve a row per grid point; non-finite is `null` |
| `units` | the units of the run |
| `status` | `{ ok, points, failed }`; a failed point is `null` in every curve |
| `uncertainty` | the band of the draws, if requested ([Uncertainty bands](#uncertainty-bands)) |
| `provenance` | `{ model, panel, model_sha256, variant, engine, sbmlsim, seconds, created }` |

#### Map panels and live figures

Both refuse draws with a 422.

- **A map panel** answers as a panel of one point, or of a grid of its knobs.
- **A live figure** runs one state of its knobs (a grid is a 422) and answers `{ contract: "livefigure/2", spec_hash, elements, provenance, status }`. Each bound element gives `simulation`, `x` and `y`. A binding with `simulation: null`, `points` (run keys) and `at` is one point per run, at the row whose x equals `at`, with `points`, `x_unit` and `unit`. `status` is `{ ok, simulations, failed }`.

**Formulas.** A binding's `x` (`null` for time), `y` and `yerr` are `{tree, factor, unit}`, evaluated row by row in model units (`evaluate`, `bindingValues`). A tree is a number, `["sel", selection]`, `["knob", id]`, `["+" | "-" | "*" | "/" | "^", a, b]`, `["neg", a]` or `["fn", name, ...]` with a numpy function (`exp`, `log`, `log10`, `log2`, `sqrt`, `abs`, `sign`, trigonometric and hyperbolic functions and their inverses, `minimum`, `maximum`). Arithmetic gives the bits of the service; `^` and the functions are within `FUNCTION_ULPS` (4) units in the last place, and `^` follows numpy where JavaScript differs (`numpyPower`).

#### Population panels

A request runs the virtual patients at one `scan` value of the declaration. Knobs in `values` take their value, others their default; an optional knob left out or `null` is unknown (flag 0).

| status | when |
|---|---|
| 422 | an undeclared knob, the scan knob in `values`, an unknown scan value, `null` for a non-optional knob, a value out of bounds or not a choice |
| 500 | another contract than `populationpanel/1`, more patients than `MAX_DRAWS` (256) or simulations than `MAX_POPULATION_SIMULATIONS` (4096), a missing flag of an optional knob, a curve not in model units |

Each patient is one simulation on the population SBML with its scores; its scalars are their trees evaluated on its curves, in order, times `factor`. The answer is `{ contract: "populationresult/1", spec_hash, scan, scalars, draws, units, provenance, status }`, a value per patient (non-finite `null`) and `status` `{ ok, patients, failed }`. Scalars with a function are within `FUNCTION_ULPS`, the others give the bits of the service.

#### The output of a run

- A `grid` run without `changes` outputs `{"uniform": {"steps": points}}`.
- Other runs output their times exactly: `grid` plus the change times, `times`, or `"integrator_steps"` for `steps`. A change after the start gives two rows, before and after.
- For integrator steps the answer's x is `(t + x_shift) * x_factor`, and a grid is a 422.

**Steady state.** A recipe with `steady_state` (`{absolute_tolerance, relative_tolerance, max_time}`) equilibrates the model at the request's pre-initialization before the start; no steady state is a failed point.

**Forms.** `forms` (`{time, target, constant, terms, at, when}`) are changes to `constant + Σ factor * value(selection)` from the state just before the change. `constant` and the factors are numbers or knob trees, which add comparisons, logic (each 1 or 0) and `["piecewise", v1, c1, ..., otherwise]`. A form applies at the knob state `at` (absent: always) where `when` is not 0 (`formApplies`).

**Conversions.** A curve with `conversion` (`{factor, offset}`) is its value times the conversion factor plus its offset (`curveValue`).

#### Draws of distrib

A run of a panel which declares a seed carries it as `seed` (since 0.81.0), and the [draws of distrib](simulating.md#draws-of-distrib) of its model come from it. The service runs a panel as a scan of its seed, so the request of the point of the flat index `i` of a run carries `child_seed(seed, i)` (`childSeed` of `calls.mjs`, the seed itself for the point 0), as the service draws it:

| run | the point `i` |
|---|---|
| a panel or a map panel | the point `i` of its grid; a state alone is the point 0 |
| the band of a panel | the draw `d` of the point `g` is `i = g * draws + d`, the draws a run of their own |
| a population panel | the patient `i` |
| a live figure | every simulation the point 0: its run carries the seed of its point of the experiment |

The answers have the bits of the service. A run of a model which draws (the `draws` of its `model.json`) without a seed is the 422 of the service, which names the draws and `PanelSimulation(seed=...)`; a seed which is no integer of `[0, 2^64)` is a 500. The bundle is read with `parseJson`, so a seed past 2^53 keeps its digits, and the answers are written with `stringifyJson`.

#### Uncertainty bands

A panel whose run carries an `uncertainty` (the fit sample of its model) runs every grid point once per requested draw. The answer's `uncertainty` holds `draws`, `fit`, `level`, `band` (per curve a `{ low, high }` per point, the percentiles over draws), `curves` (a row per draw, for a run of one point only) and `failed` (draws left out). The draws are the first of a latin hypercube sample, so the band settles as more are requested. More draws than the sample holds is a 422; a sample of more than `MAX_DRAWS` (256) a 500.

#### Limits, sharing and errors

A band covers at most `MAX_GRID` (64) points of `MAX_DRAWS` (256) draws, a map panel `MAX_GRID` points, a live figure `MAX_LIVE_SIMULATIONS` (256) simulations.

Points of one model, end and pre-initialization are one run, shared by the panels of a page. A run in flight is joined; a successful run is cached. An aborted request is rejected with its reason; a run is dropped when all its requests aborted.

An error is `{"detail": "..."}`:

| status | when |
|---|---|
| 404 | a route, model or panel which does not exist, a model without an app |
| 405 | a route of another method, with `Allow` |
| 422 | a refused request |
| 500 | a bundle or model which does not load, a run which fails other than by integration |

### The bundle, `panelbundle/8`

`python -m sbmlsim.serve --model id=module:attribute --export DIR` writes the bundle of every model into `DIR/<model id>/`:

```text
DIR/<model id>/bundle.json
DIR/<model id>/models/<model key>/model.xml     the SBML the export writes
DIR/<model id>/models/<model key>/model.wasm    sbmlsim-core compile
DIR/<model id>/models/<model key>/model.json    sbmlsim-core compile
```

| key of `bundle.json` | what it holds |
|---|---|
| `contract` | `"panelbundle/8"` (since 0.82.0, whose uncertainty carries the `noise` of the curves of a fitted error model); other contracts are refused |
| `model`, `variant`, `title`, `sbmlsim`, `created` | the model id, the default variant, the title, the exporting sbmlsim version, the export time |
| `answers` | per variant: `app`; per panel `declaration`, `data`, `run`; per map panel (`maps`) and population panel (`populations`) `declaration`, `run`; per live figure (`figures`) `declaration`, `runs` |
| `models` | per model key: `sbml` and `compiled` directories, `variant`, `selections`, `settings`, `absolute_tolerances` per state; keys sharing a `compiled` directory share one compiled model |

A `run` holds `variant`, `model`, `model_sha256`, `start`, `end`, `points`, `changes`, `output`, `times`, `x`, `x_factor`, `x_shift`, `steady_state`, `units`, `curves`, `forms`, `preinit`, `knobs`, optionally `seed` (since 0.81.0, [Draws of distrib](#draws-of-distrib)) and optionally `uncertainty` (`fit`, `level`, `seed`, `default_draws`, `max_draws`, `parameters`, `draws`, `noise`). `noise` (since 0.82.0) maps a curve whose observable has a fitted error model to its noise, `{kind, a, b, s, group, fit}` with `a` in the unit of the curve; the answer of a run with draws repeats it as `uncertainty.noise` and carries the prediction band of the observations of these curves, `uncertainty.prediction[curve][point]` (`low`, `high`, the quantiles of the level of the band of the mixture of the noise over the draws, [the prediction band](stats.md#the-prediction-band-of-an-error-model)), next to `uncertainty.band`. A population `run` adds `known`, `scores`, `draws`, `scalars` and `scan`. The export compiles derived knob targets into the model, so no simulation semantics live in JavaScript.

### A static panel app

1. Export the bundle with sbmlsim:

    ```bash
    python -m sbmlsim.serve --model glimepiride=pkdb_models.models.glimepiride:MODEL --export site/bundles
    ```

2. Compile every model of the bundle into its directory ([preparing a model](compiling.md#preparing-a-model)):

    ```bash
    for dir in site/bundles/glimepiride/models/*/; do
      uv run scripts/prepare_model.py "$dir/model.xml" -o "$dir/prepared.xml"
      sbmlsim-core compile "$dir/prepared.xml" -o "$dir"
    done
    ```

3. Copy the host next to the page, the runtime in `runtime/` next to `panels.mjs`:

    ```bash
    mkdir -p site/sbmlsim-core
    cp js/loader.mjs js/stepper.mjs js/calls.mjs js/compile.mjs js/pool.mjs js/worker.mjs js/panels.mjs js/noise.mjs site/sbmlsim-core/
    sbmlsim-core runtime -o site/sbmlsim-core/runtime
    ```

4. Register the endpoint with [sbmlsim-web](https://matthiaskoenig.github.io/sbmlsim-web/) (its IIFE build defines `sbmlsimWeb`); an element whose `endpoint` starts with `local:` is answered by the function registered under that name:

    ```html
    <script src="sbmlsim-web.iife.js"></script>
    <script type="module">
      import { createPanelEndpoint } from "./sbmlsim-core/panels.mjs";
      sbmlsimWeb.registerEndpoint("local:glimepiride", createPanelEndpoint({ bundle: "./bundles/glimepiride/bundle.json" }));
    </script>
    <sbmlsim-app endpoint="local:glimepiride" model="glimepiride"></sbmlsim-app>
    ```

5. Serve the directory over HTTP(S); module workers do not run from `file://`.

### A panel app of one file

`createInlineEndpoint({ bundle, files, engine, mathlib, workers })` of [the inline build](#the-inline-build) answers from a bundle held in memory (the bundle as its JSON text or an object, its compiled models as bytes by path, the runtime as bytes). The text keeps a seed past 2^53, which `JSON.parse` of a page rounds to a double (since 0.81.0); an object whose seed is such a double is refused, since it is another seed. Its workers start from a `blob:` URL, so the page opens from `file://` ([Python](python.md#a-page-of-one-file)).

## The inline build

`js/inline.mjs` is the host as one classic script with the global `sbmlsimCore`. The python package returns it from `sbmlsim_core.web.script()` and ships it with the runtime ([Python](python.md#a-page-of-one-file)). Its members:

| area | members |
|---|---|
| simulation | `createRuntime`, `createCompiler`, `CompileError`, `createPool` |
| figures | `loadPlot`, `Plot`, `PlotError`, `attachFigure`, `FigureHandle`, `formatValue`, `hydrateFigures`, `figureSpec` |
| PEtab | `openPetab`, `PetabError` |
| analyses | `createStats`, `createSampling`, `createSensitivity`, `createChaos`, `createUncertainty` and their errors (`StatsError`, `SamplingError`, `SensitivityError`, `ChaosError`, `UncertaintyError`) |
| summaries | `boxStats`, `histogram` |
| panels | `createInlineEndpoint`, `blobWorkers`, `WORKER_SOURCE`, `BUNDLE_CONTRACT`, `CORE_VERSION`, `ENGINE` |
