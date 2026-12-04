# sbmlsim-core

[sbmlsim-core](https://matthiaskoenig.github.io/sbmlsim-core/) compiles an SBML model to WebAssembly (`model.wasm` with its description `model.json`). Python simulates it with the native SUNDIALS integrator and uses Wasmtime for the model and its math library. The same compiled model runs in a browser with the [JavaScript host](https://www.npmjs.com/package/sbmlsim-core).

## Install

```bash
pip install sbmlsim-core
```

One abi3 wheel per platform for python 3.14 or newer: linux (x86_64, aarch64, manylinux_2_28), macOS (arm64, x86_64) and windows (x86_64). There is no source distribution; a build from source is described in the [repository](https://github.com/matthiaskoenig/sbmlsim-core).

## Compile and simulate

The compiler reads SBML Level 3 (version 1 or 2) core, flat and without a required package but `distrib`, whose uncertainties of a fitted parameter annotate it and are ignored.

```python
import sbmlsim_core

compiled = sbmlsim_core.compile_sbml(sbml_text)  # optimize=True, jacobian="auto"
runtime = sbmlsim_core.Runtime()
model = runtime.load_compiled(compiled)
instance = model.instance()  # one per thread
out = instance.simulate(request)  # request: a dict of simulation/1
out.columns, out.values  # names, float64 array (rows, columns)
# a batch on rayon threads, the results in the order of the requests
results = model.simulate_many(requests, threads=None)
```

Pass `cache_dir` to `compile_sbml` to reuse portable compiler output across runs. To load saved artifacts, pass their Wasm bytes and description dictionary to `runtime.load(wasm, description)`.

`model.wasm` and `model.json` written from `compiled.wasm` and `compiled.description` are what the JavaScript host loads, so a model compiled in python is simulated in a page without a server. The request and its fields, the errors and the semantics are documented on the [pages of sbmlsim-core](https://matthiaskoenig.github.io/sbmlsim-core/python/).

`sbmlsim_core.web.figure_script()` is the script of a static report whose `<figure data-figure="KEY">` elements hold an inline SVG and a child `<script type="application/json" data-figure-spec="KEY">` with its `figure/1` spec: the inline build plus the renderer (`plot_wasm()`) as base64, which makes the figures interactive (legend toggles, selection, read-out) when the page loads, with no network.

`sbmlsim_core.chart` builds the figures in python, pure python on numpy: a `Chart` of plots (`ChartPlot`, `ChartAxis`) whose curves, bands, bars, heat maps, contours, texts and colour bars take sequences, numpy arrays, quantities of pint and data arrays of xarray (both optional, read by duck typing), drawn with `chart.svg()`, `chart.png()` or `chart.save("figure.svg")`, see [Charts](https://matthiaskoenig.github.io/sbmlsim-core/chart/).

## License

MIT for the code of sbmlsim-core. The extension embeds `engine.wasm`, which links SUNDIALS (BSD-3-Clause) and KLU and BTF of SuiteSparse (LGPL-2.1-or-later), so the wheel is under `MIT AND BSD-3-Clause AND LGPL-2.1-or-later` and carries `LICENSE` and `THIRD_PARTY.md`.

Standalone ODE exports use `from sbmlsim_core import OdeSystem`. Read original SBML bytes or a path with `OdeSystem.from_sbml`, then `render("python")` or `write("model.md")`. Seven targets share the Rust generator; see [ODE source exports](https://matthiaskoenig.github.io/sbmlsim-core/odes/).
