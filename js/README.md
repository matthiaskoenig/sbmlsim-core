# sbmlsim-core

Simulate SBML models in browsers and in Node. [sbmlsim-core](https://matthiaskoenig.github.io/sbmlsim-core/) compiles an SBML model into a WebAssembly module (`model.wasm` with its description `model.json`) and simulates it with its engine (`engine.wasm`: CVODE and IDA of SUNDIALS with the sparse solver KLU), with the semantics of [sbmlsim](https://matthiaskoenig.github.io/sbmlsim/) and bitwise the same results on every host. This package is its JavaScript host: plain ES modules without dependencies, the engine and its math library included.

| module | import | what it is |
|---|---|---|
| `loader.mjs` | `sbmlsim-core` | runs `engine.wasm`, `mathlib.wasm` and a compiled `model.wasm` |
| `compile.mjs` | `sbmlsim-core/compile` | compiles SBML text into `model.wasm` and its description with `compiler.wasm` |
| `petab.mjs` (since 0.39.0) | `sbmlsim-core/petab` | a problem of PEtab v2 read, simulated and evaluated (log-likelihood, `chi2`, priors, simulation table) |
| `stats.mjs` (since 0.43.0) | `sbmlsim-core/stats` | the statistics of the analyses with `compiler.wasm`: every function of `sbmlsim_core.stats` of python (metrics of a fit, Fisher information, posterior, draws, probability statements), with its bits |
| `sampling.mjs` (since 0.46.0) | `sbmlsim-core/sampling` | the designs of a scan of sbmlsim (`design/1`, the unit cube of a record), the distributions of the designs (quantiles, distribution functions, units), the formulas of distrib, the domains an SBML model states and the local index of a local design, with `compiler.wasm`: every function of `sbmlsim_core.sampling` of python, with its bits and errors |
| `sensitivity.mjs` (since 0.46.0) | `sbmlsim-core/sensitivity` | the global sensitivity analysis with `compiler.wasm`: the designs of Saltelli, FAST and Morris, the estimators of their indices and the classes of the IPCS, every function of `sbmlsim_core.sensitivity` of python, with its bits and errors |
| `chaos.mjs` (since 0.46.0) | `sbmlsim-core/chaos` | the polynomial chaos expansion with `compiler.wasm`: its basis, its fit with the choice of its degree and its Sobol indices, and its surrogate, every function of `sbmlsim_core.chaos` of python, with its bits and errors |
| `uncertainty.mjs` (since 0.46.0) | `sbmlsim-core/uncertainty` | the propagation of uncertainty with `compiler.wasm`, the contract `propagation/1` as asks and tells, and the moments of an uncertain value, every name of `sbmlsim_core.uncertainty` of python, with its bits and errors |
| `units.mjs` (since 0.45.0) | `sbmlsim-core/units` | the units of pint: the factor of a unit expression to the root units and its dimensions, conversion factors, units defined |
| `scan.mjs` (since 0.45.0) | `sbmlsim-core/scan` | a scan of sbmlsim (a simulation, its dimensions and observables) planned in `compiler.wasm`, simulated with the loader or a pool and assembled into its result, and the references of the targets of a design (since 0.46.0), computed by the engine core |
| `fitproblem.mjs` (since 0.48.0) | `sbmlsim-core/fitproblem` | the requests `fit/1` of a fit of sbmlsim (`fitproblem/1`) planned in `compiler.wasm`, the compiled models of the fit and the fit of a request ask/tell (`fitRequest`) |
| `fit.mjs` (since 0.48.0) | `sbmlsim-core/fit` | the fit of a document and the analyses of a fit (`fit`, `analyses`, `fisher`, `posterior`, `metrics`, `profile`, `predictiveCheck`) in a page, every function of `sbmlsim_core.fitproblem` of python by the same name |
| `kernel.mjs` (since 0.41.0) | `sbmlsim-core/kernel` | instantiates the batched kernel of a model (`compiler.compileKernel`), which advances many instances of it per call |
| `pool.mjs` (with `worker.mjs`) | `sbmlsim-core/pool` | a pool of Web Workers (worker threads in Node) which run the loader off the main thread |
| `panels.mjs` | `sbmlsim-core/panels` | the routes of the panel service of sbmlsim, answered inside a page from an exported bundle (`panelbundle/6`): the panels, the map panels, the live figures and, since 0.65.0, the population panels (`GET .../populations/{id}`, `POST .../populations/{id}/simulate` with `{values?, scan, variant?}`, answered as `populationresult/1`: the scalars and draws of every patient at one value of the scan, a patient which does not integrate `null` in every scalar and draw and listed in `status.failed`) |
| `summary.mjs` (since 0.65.0) | `sbmlsim-core/summary` | the summaries of a sample of a population panel: `boxStats(values, whis = 1.5)` (the box of the mark `box`) and `histogram(values, bins = 20)` (the mark `histogram`), as `box_stats` and `histogram` of `sbmlsim.sensitivity.plots` compute them, by their bits; also `sbmlsimCore.boxStats` and `sbmlsimCore.histogram` of the inline build |
| `simulate.mjs` | the command `sbmlsim-core-simulate` | the CSV of a simulation in Node |

A model is compiled in the host with `compile.mjs`, or ahead of time with the command line of the repository (`sbmlsim-core compile model.xml -o DIR`). Both run the same compiler, so a model compiled in a page gives the `model.wasm` the command line writes, byte for byte.

## Install

```bash
npm install sbmlsim-core
```

or import the modules from a CDN, which serves them with the headers every origin may read:

```js
import { createPanelEndpoint } from "https://cdn.jsdelivr.net/npm/sbmlsim-core@0.78.0/panels.mjs";
```

A pool started from a module of another origin starts its workers through a module of the page's own origin, so the CDN works for the workers as well. The engine needs fixed-width SIMD of WebAssembly: Chrome 91, Firefox 89, Safari 16.4 or newer, Node 20 or newer.

## Simulate a model

```js
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { createRuntime } from "sbmlsim-core";

// the engine and its math library are files of the package; a page fetches them from where it
// serves them
const file = (specifier) => readFile(fileURLToPath(import.meta.resolve(specifier)));
const runtime = await createRuntime({
  engine: await file("sbmlsim-core/runtime/engine.wasm"),
  mathlib: await file("sbmlsim-core/runtime/mathlib.wasm"),
});
// model.wasm and model.json of `sbmlsim-core compile model.xml -o model`
const instance = await runtime.instantiate(
  await readFile("model/model.wasm"),
  await readFile("model/model.json", "utf8"),
);
const { columns, nRows, values } = instance.simulate({
  contract: "simulation/1",
  start: 0,
  end: 100,
  output: { uniform: { steps: 100 } },
  preinit: [["k1", 0.5]],
  changes: [],
  steady_state: null,
  selections: ["time", "[S1]"],
  settings: {
    relative_tolerance: 1e-8,
    absolute_tolerance: { scalar: 1e-12 },
    maximum_num_steps: 20000,
    maximum_time_step: 0,
    initial_time_step: 0,
    stiff: true,
    linear_solver: "auto",
    jacobian: "auto",
  },
});
// values: a Float64Array of nRows rows of columns.length values, row major
```

A simulation is one synchronous call; in a page it belongs into a worker:

```js
import { createPool } from "sbmlsim-core/pool";

const pool = await createPool({ engine, mathlib }); // WebAssembly.Modules or their bytes
await pool.addModel("model", modelWasm, modelJson);
const result = await pool.simulate("model", request, { signal });
pool.close();
```

## Compile a model in the host

```js
import { createCompiler } from "sbmlsim-core/compile";

const compiler = await createCompiler({
  compiler: await file("sbmlsim-core/runtime/compiler.wasm"),
});
const { wasm, description } = compiler.compile(await readFile("model.xml", "utf8"));
const instance = await runtime.instantiate(wasm, description);
```

`compiler.wasm` is the compiler of the command line built for `wasm32-unknown-unknown`: the same reader of SBML, the same model representation and the same code generation, so the module and the description are the ones of `sbmlsim-core compile`. It reads no file and imports nothing of the host, so a page compiles a model a visitor drops into it without a server.

`compile` is synchronous and takes a few milliseconds for a model of the size of the repressilator; a model which the compiler refuses raises a `CompileError` with its message. `optimize: false` leaves the optimizer of the compiler out (the results are the same) and `jacobian` is `"auto"`, `"difference-quotient"` or `"analytic"`, as the command line takes them. One compiler compiles any number of models, one after the other.

## Evaluate a PEtab problem

Since 0.39.0:

```js
import { openPetab } from "sbmlsim-core/petab";

// the files of the problem by their names: the YAML file, the tables and the SBML of its
// models, as text or bytes
const problem = await openPetab({ compiler, runtime, files }); // or { compiler, pool, files }
problem.parameters; // the estimated parameters, with problem.nominal, problem.lower, problem.upper
// at the nominal values: llh, chi2, logPrior, unnormLogPosterior, simulationTable, ...
const evaluation = await problem.evaluate();
const atX = await problem.evaluate([0.5, 0.4, 3]);
const simulations = await problem.simulations(); // [{ model, request, result }], the time courses
// since 0.40.0, the fit of the command line (`sbmlsim-core petab --fit`): x, objective, status, runs, ...
const fit = await problem.fit({ starts: 4, signal, onStep: ({ step }) => {} });
problem.close();
```

The problem is read, planned and evaluated by `compiler.wasm` (the Rust of the command line `sbmlsim-core petab` and of `sbmlsim_core.petab` in python), and its simulations run on `engine.wasm`, on the thread of the caller with a `runtime` or on the workers of a `pool`. Both hosts run the same engine, so a page gives the log-likelihood and the simulation table of the command line bit for bit. A problem which is not read or planned raises a `PetabError` with the reason; a simulation which fails is a failure of the evaluation (`failures`) and a log-likelihood of `NaN`. A fit (since 0.40.0) runs the optimizer of `sbmlsim-fit` in `compiler.wasm`, which asks for the simulations of every step and gets them from the engine of the page, so it finds the optimum of the command line; its jacobian is the finite differences of the simulations.

## Draw a figure

`plot.wasm` is the renderer of the figures of sbmlsim (a `figure/1` spec) built for `wasm32-wasip1`: it gives the SVG the python package draws, byte for byte, the geometry of the figure in pixels and the data point under a pointer. Every call is synchronous (5 to 10 ms for the benchmark figure in Node), so a redraw on a knob drag runs on the main thread:

```js
import { loadPlot } from "sbmlsim-core/plot";

const plot = await loadPlot(new URL("./plot.wasm", import.meta.url)); // a URL, a path (Node), an ArrayBuffer, a Uint8Array or a WebAssembly.Module
const svg = plot.render(spec); // a `figure/1` object or its JSON text
const { width, height, plots, legend_entries } = plot.geometry(spec); // width, height: the drawn size, grown by legends outside
const hit = plot.pick(spec, x, y, 8); // { plot, element, index, values } in data units, or null
```

`pick` parses the spec and plans the layout on every call. A figure a pointer moves over is prepared once, which answers without either (about 0.1 ms per pick in Node for the benchmark figure):

```js
const figure = plot.prepare(spec); // parsed and laid out once
canvas.onpointermove = (event) => show(figure.pick(event.offsetX, event.offsetY));
figure.svg(); // the same bytes as plot.render(spec)
figure.geometry();
figure.dispose(); // frees it in the module; a disposed figure throws when it is used; a figure dropped without `dispose()` is released when it is garbage collected, which is no deterministic point, so dispose it
```

Since 0.78.0 a column of a spec may be `{"f64": "<base64>"}`, the base64 of its doubles in little endian order, beside an array of numbers and `null`; the renderer reads both, and `columnValues(column)` (`import { columnValues } from "sbmlsim-core/plot"`) gives a `Float64Array` of either, a gap NaN.

The module builds the figures of a fit too (waterfall, optimizer traces, goodness of fit, Bland-Altman, residuals, cost per group, parameters, observables, profile likelihoods, correlations, sensitivity indices), the specs the python package builds; see the [fit plots page](https://matthiaskoenig.github.io/sbmlsim-core/fitplots/):

```js
import { createFitPlots, loadPlot } from "sbmlsim-core/plot";

const { waterfall, goodnessOfFit } = createFitPlots({ plot });
const svg = plot.render(waterfall({ runs: fit.runs })); // or plot.fitPlot("waterfall", { runs })
```

A spec the renderer refuses raises a `PlotError` whose message is `path: what is wrong`, and the `Plot` stays usable. Any other failure out of the module (a panic, which aborts it, a trap, a stack overflow, an exhausted memory) leaves its memory in an unknown state, so that `Plot` is broken: the call throws an `Error` which carries the message of the panic, every later call throws too, and `loadPlot` gives a new instance. A string is a path in Node and a URL in a browser. A page which inlines everything uses `sbmlsimCore.loadPlot` of the inline build with the bytes of `sbmlsim_core.plot_wasm()`.

## A static app of interactive panels

`python -m sbmlsim.serve --model id=module:attribute --export DIR` of sbmlsim writes the panels and the app of a model as a bundle; `createPanelEndpoint` answers the routes of the service from it, with the simulations on a pool of workers, and the components of [sbmlsim-web](https://matthiaskoenig.github.io/sbmlsim-web/) draw them:

```html
<!-- the IIFE build of sbmlsim-web, a release with registerEndpoint -->
<script src="sbmlsim-web.iife.js"></script>
<script type="module">
  import { createPanelEndpoint } from "https://cdn.jsdelivr.net/npm/sbmlsim-core@0.78.0/panels.mjs";

  sbmlsimWeb.registerEndpoint(
    "local:glimepiride",
    createPanelEndpoint({ bundle: new URL("./bundle/bundle.json", location.href) }),
  );
</script>
<sbmlsim-app endpoint="local:glimepiride" model="glimepiride"></sbmlsim-app>
```

The [glimepiride app](https://matthiaskoenig.github.io/sbmlsim-web/examples/glimepiride/) is built this way. The [JavaScript page](https://matthiaskoenig.github.io/sbmlsim-core/javascript/) of the documentation describes every module, option and route.

`figure.mjs` (since 0.28.0) makes a rendered figure interactive (`attachFigure(container, plot, spec, { readout, select, toggle, format })`, a `FigureHandle` with `hidden()`, `selected()`, `update(spec)` and `dispose()`): the legend entries are toggle buttons (click, Enter, Space; Shift+Enter selects, Escape clears), a click on a point or a curve selects its group, and a tooltip reads out the point under the pointer. Since 0.52.0 `update(spec)` recolours the polygons of a `polygons` element in place when only their `values` or `scale` changed (with `plot.colors`, the fills of the renderer), and a click, Enter or Space on a polygon of a `pickable` element dispatches `sbmlsim-pick` on the container with `{element, polygon, index}`. `hydrate.mjs` (`sbmlsim-core/hydrate`, since 0.28.0) does it for a static report: `await hydrateFigures(document, { wasm })` attaches every `<figure data-figure="KEY">` whose direct child `<script type="application/json" data-figure-spec="KEY">` holds its `figure/1` spec (the static SVG may be a direct child or deeper inside the figure), marks it `data-hydrated` (a second call skips it) and leaves a broken one static with a `console.warn`. Since 0.74.0 a figure may carry its spec beside the page instead (`data-figure-spec-src="URL"`, a script which calls `sbmlsimCore.figureSpec(document.currentScript, spec)`), which is loaded when the figure comes near the viewport, so a page of many figures carries the numbers of none of them. See the [JavaScript page](https://matthiaskoenig.github.io/sbmlsim-core/javascript/#interactive-figures).

## License

The JavaScript is MIT licensed. `runtime/engine.wasm` contains SUNDIALS (BSD-3-Clause) and KLU with AMD, COLAMD and BTF of SuiteSparse (LGPL-2.1-or-later), whose notices and sources are named in `runtime/THIRD_PARTY.md`, which also names the crates in `runtime/plot.wasm`, the renderer of the figures of sbmlsim (charton under Apache-2.0 and permissively licensed crates, with the texts of their licenses); the package as a whole is `MIT AND BSD-3-Clause AND LGPL-2.1-or-later AND Apache-2.0`.
