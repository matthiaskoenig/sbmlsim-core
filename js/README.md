<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/matthiaskoenig/sbmlsim-core/develop/docs/images/brand/logo-dark.svg">
  <img src="https://raw.githubusercontent.com/matthiaskoenig/sbmlsim-core/develop/docs/images/brand/logo.svg" width="438" height="96" alt="sbmlsim-core">
</picture>

# sbmlsim-core

Simulate SBML models in browsers and in Node. [sbmlsim-core](https://matthiaskoenig.github.io/sbmlsim-core/) compiles an SBML model into a WebAssembly module (`model.wasm` with its description `model.json`) and simulates it with its engine (`engine.wasm`: CVODE and IDA of SUNDIALS with its own sparse direct solver), with the semantics of [sbmlsim](https://matthiaskoenig.github.io/sbmlsim/) and bitwise the same results on every host. This package is its JavaScript host: plain ES modules without dependencies, the engine and its math library included.

| module | import | what it is |
|---|---|---|
| `loader.mjs` | `sbmlsim-core` | runs `engine.wasm`, `mathlib.wasm` and a compiled `model.wasm` |
| `compile.mjs` | `sbmlsim-core/compile` | compiles SBML text into `model.wasm` and its description with `compiler.wasm` |
| `petab.mjs` | `sbmlsim-core/petab` | a PEtab v2 problem read, simulated, evaluated and fitted |
| `results.mjs` | `sbmlsim-core/results` | the store of the results of a problem (`results/1`), which python and Rust read |
| `stats.mjs` | `sbmlsim-core/stats` | the statistics of the analyses of a fit, as `sbmlsim_core.stats` |
| `sampling.mjs` | `sbmlsim-core/sampling` | the designs and distributions of a scan, the distrib formulas and the domains of a model, as `sbmlsim_core.sampling` |
| `sensitivity.mjs` | `sbmlsim-core/sensitivity` | global sensitivity analysis (Saltelli, FAST, Morris) and the IPCS classes, as `sbmlsim_core.sensitivity` |
| `chaos.mjs` | `sbmlsim-core/chaos` | the polynomial chaos expansion, its fit and its surrogate, as `sbmlsim_core.chaos` |
| `uncertainty.mjs` | `sbmlsim-core/uncertainty` | the propagation of uncertainty (`propagation/1`) and the moments of an uncertain value, as `sbmlsim_core.uncertainty` |
| `units.mjs` | `sbmlsim-core/units` | the units of pint: factors, dimensions, conversions |
| `scan.mjs` | `sbmlsim-core/scan` | a scan of sbmlsim planned in `compiler.wasm` and simulated with the loader or a pool |
| `fitproblem.mjs` | `sbmlsim-core/fitproblem` | a fit problem of sbmlsim (`fitproblem/1`) planned into `fit/1` requests |
| `fit.mjs` | `sbmlsim-core/fit` | the fit of a document and its analyses (`fit`, `analyses`, `fisher`, `posterior`, `metrics`, `profile`, `predictiveCheck`) |
| `kernel.mjs` | `sbmlsim-core/kernel` | the batched kernel of a model, which advances many instances per call |
| `pool.mjs` (with `worker.mjs`) | `sbmlsim-core/pool` | a pool of Web Workers (worker threads in Node) which run the loader off the main thread |
| `panels.mjs` | `sbmlsim-core/panels` | the routes of the panel service of sbmlsim, answered inside a page from an exported bundle (`panelbundle/8`): panels, map panels, live figures and population panels |
| `noise.mjs` | `sbmlsim-core/noise` | the prediction band of the noise of a fitted error model over the draws of a band, the bits of `prediction_band` of `stats` on the functions of `mathlib.wasm` |
| `summary.mjs` | `sbmlsim-core/summary` | `boxStats(values, whis = 1.5)` and `histogram(values, bins = 20)` of a sample of a population panel |
| `simulate.mjs` | the command `sbmlsim-core-simulate` | the CSV of a simulation in Node |

A model is compiled in the host with `compile.mjs`, or ahead of time with the command line of the repository (`sbmlsim-core compile model.xml -o DIR`). Both run the same compiler, so a model compiled in a page gives the `model.wasm` the command line writes, byte for byte.

## Install

```bash
npm install sbmlsim-core
```

or import the modules from a CDN, which serves them with the headers every origin may read:

```js
import { createPanelEndpoint } from "https://cdn.jsdelivr.net/npm/sbmlsim-core@0.109.0/panels.mjs";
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

`compiler.wasm` is the compiler of the command line built for `wasm32-unknown-unknown`, so the module and the description are the ones of `sbmlsim-core compile`. It reads no file and imports nothing from the host, so a page compiles a model without a server.

`compile` is synchronous; a refused model raises a `CompileError`. Options: `optimize` (default `true`) and `jacobian` (`"auto"`, `"difference-quotient"` or `"analytic"`), as on the command line.

## Evaluate a PEtab problem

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
// the fit of the command line (`sbmlsim-core petab --fit`): x, objective, status, runs, ...
const fit = await problem.fit({ starts: 4, signal, onStep: ({ step }) => {} });
// the analyses at a point, the inputs of createFitPlots: profiles, correlation, sensitivity
const profiles = await problem.profile(fit.x, { onPoint: (point) => {}, signal });
const fisher = await problem.fisher(fit.x);
const sobol = await problem.sensitivity({ samples: 512, onProgress: ({ done, total }) => {} });
const curves = await problem.predict(fit.x, { points: 200 });
// the samples of the posterior by Markov chain Monte Carlo, the chains of `petab --sample`
const sampled = await problem.sample(fit.x, { method: "ensemble", samples: 2000, signal });
// the selection of a model among candidates by the AIC of their fits, the models of `petab --select`
const selection = await problem.select({ space: modelSpaceTsv, method: "forward", starts: 10, signal });
problem.close();
```

The problem is read, planned and evaluated by `compiler.wasm`, and its simulations run on `engine.wasm`, on the caller's thread with a `runtime` or on the workers of a `pool`, with the log-likelihood and simulation table of the command line bit for bit. A problem which cannot be read or planned raises a `PetabError`; a failed simulation is listed in `failures` and gives a log-likelihood of `NaN`. The fit finds the optimum of the command line.

## Draw a figure

`plot.wasm` is the renderer of the figures of sbmlsim (a `figure/1` spec) built for `wasm32-wasip1`: it gives the SVG the python package draws, byte for byte, the geometry of the figure in pixels and the data point under a pointer. Every call is synchronous:

```js
import { loadPlot } from "sbmlsim-core/plot";

const plot = await loadPlot(new URL("./plot.wasm", import.meta.url)); // a URL, a path (Node), an ArrayBuffer, a Uint8Array or a WebAssembly.Module
const svg = plot.render(spec); // a `figure/1` object or its JSON text
const { width, height, plots, legend_entries } = plot.geometry(spec); // width, height: the drawn size, grown by legends outside
const hit = plot.pick(spec, x, y, 8); // { plot, element, index, values } in data units, or null
```

`pick` parses the spec and plans the layout on every call. For a figure a pointer moves over, prepare it once:

```js
const figure = plot.prepare(spec); // parsed and laid out once
canvas.onpointermove = (event) => show(figure.pick(event.offsetX, event.offsetY));
figure.svg(); // the same bytes as plot.render(spec)
figure.geometry();
figure.dispose(); // frees it in the module; a disposed figure throws when it is used; a figure dropped without `dispose()` is released when it is garbage collected, which is no deterministic point, so dispose it
```

A column of a spec may be `{"f64": "<base64>"}`, the base64 of its doubles in little endian order, beside an array of numbers and `null`; the renderer reads both, and `columnValues(column)` (`import { columnValues } from "sbmlsim-core/plot"`) gives a `Float64Array` of either, a gap NaN.

The module builds the figures of a fit too, the specs of the python package; see the [fit plots page](https://matthiaskoenig.github.io/sbmlsim-core/fitplots/):

```js
import { createFitPlots, loadPlot } from "sbmlsim-core/plot";

const { waterfall, goodnessOfFit } = createFitPlots({ plot });
const svg = plot.render(waterfall({ runs: fit.runs })); // or plot.fitPlot("waterfall", { runs })
```

A refused spec raises a `PlotError` (`path: what is wrong`) and the `Plot` stays usable. Any other failure (a panic, trap or exhausted memory) breaks that `Plot`: every later call throws, and `loadPlot` gives a new instance.

## A static app of interactive panels

`python -m sbmlsim.serve --model id=module:attribute --export DIR` of sbmlsim writes the panels and the app of a model as a bundle; `createPanelEndpoint` answers the routes of the service from it, with the simulations on a pool of workers, and the components of [sbmlsim-web](https://matthiaskoenig.github.io/sbmlsim-web/) draw them:

```html
<!-- the IIFE build of sbmlsim-web, a release with registerEndpoint -->
<script src="sbmlsim-web.iife.js"></script>
<script type="module">
  import { createPanelEndpoint } from "https://cdn.jsdelivr.net/npm/sbmlsim-core@0.109.0/panels.mjs";

  sbmlsimWeb.registerEndpoint(
    "local:glimepiride",
    createPanelEndpoint({ bundle: new URL("./bundle/bundle.json", location.href) }),
  );
</script>
<sbmlsim-app endpoint="local:glimepiride" model="glimepiride"></sbmlsim-app>
```

The [glimepiride app](https://matthiaskoenig.github.io/sbmlsim-web/examples/glimepiride/) is built this way. The [JavaScript page](https://matthiaskoenig.github.io/sbmlsim-core/javascript/) documents every module, option and route.

`figure.mjs` makes a rendered figure interactive (`attachFigure(container, plot, spec, { readout, select, toggle, format })`): legend toggles, selection and a read-out of the point under the pointer. `hydrate.mjs` (`hydrateFigures(document, { wasm })`) does it for every `<figure data-figure="KEY">` of a static report. See [Interactive figures](https://matthiaskoenig.github.io/sbmlsim-core/javascript/#interactive-figures).

## Dependencies

The package has no runtime dependencies of npm: it is plain ES modules and the WebAssembly modules of `runtime/`. `engine.wasm` contains [SUNDIALS](https://github.com/LLNL/sundials) 7.9.0 (CVODES, IDA; BSD-3-Clause) and AMD 3.3.4 of [SuiteSparse](https://github.com/DrTimothyAldenDavis/SuiteSparse) 7.14.1 (BSD-3-Clause, ported to Rust), the ordering of its own sparse direct solver (MIT); `compiler.wasm` contains the optimizers of [basin](https://github.com/jolars/basin) [4.2.1](https://github.com/jolars/basin/releases/tag/v4.2.1) (MIT OR Apache-2.0) for the fits of a page; `plot.wasm` contains [charton](https://github.com/wangjiawen2013/charton) 0.10.1 (Apache-2.0); `mathlib.wasm`, the math of the models, contains [libm](https://github.com/rust-lang/compiler-builtins/tree/main/libm) 0.2.16 (MIT). `runtime/THIRD_PARTY.md` has their notices and license texts; the README of the repository lists [every third-party crate of the modules with its license](https://github.com/matthiaskoenig/sbmlsim-core#licenses-of-every-third-party-crate).

## License

MIT (`LICENSE`), the license of the code of sbmlsim-core, which the package declares. The third-party code of the modules of `runtime/` (above) keeps its own licenses; the package carries `runtime/THIRD_PARTY.md` with their notices and texts, as BSD-3-Clause, Apache-2.0 and MIT ask of a binary distribution.
