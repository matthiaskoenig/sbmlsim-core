<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/matthiaskoenig/sbmlsim-core/develop/docs/images/brand/logo-dark.svg">
  <img src="https://raw.githubusercontent.com/matthiaskoenig/sbmlsim-core/develop/docs/images/brand/logo.svg" width="438" height="96" alt="sbmlsim-core">
</picture>

# sbmlsim-core

[sbmlsim-core](https://matthiaskoenig.github.io/sbmlsim-core/) compiles SBML model functions into native code, in the process with a JIT (Cranelift, no C compiler needed) or as C libraries. Its PyO3 bindings run the Rust engine and native SUNDIALS integrator directly. Explicit WebAssembly exports run in the [JavaScript host](https://www.npmjs.com/package/sbmlsim-core).

## Install

```bash
pip install sbmlsim-core
```

One abi3 wheel per platform for python 3.12 or newer: linux (x86_64, aarch64, manylinux_2_28), macOS (arm64, x86_64) and windows (x86_64). There is no source distribution; a build from source is described in the [repository](https://github.com/matthiaskoenig/sbmlsim-core).

## Compile and simulate

The compiler reads flat SBML core of any level and version; see [Compiling](https://matthiaskoenig.github.io/sbmlsim-core/compiling/) for the supported packages.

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

`Runtime(backend="native-c")` builds C libraries with the C compiler of the machine instead of the JIT, and `"native-tiered"` starts on the JIT and takes the library when it is built; every backend computes the same bits. Pass `cache_dir` to `Runtime` to reuse compiled native libraries across processes. Load original SBML with `runtime.load_sbml(sbml_text)` or use `runtime.load_compiled(compiled)` for native compiler output.

`model.wasm` and `model.json` written from `compiled.wasm` and `compiled.wasm_description` are what the JavaScript host loads, so a model compiled in python is simulated in a page without a server. The request and its fields, the errors and the semantics are documented on the [pages of sbmlsim-core](https://matthiaskoenig.github.io/sbmlsim-core/python/).

`sbmlsim_core.web.figure_script()` is the script of a static report whose `<figure data-figure="KEY">` elements hold an inline SVG and the `figure/1` spec of the figure, as a child `<script type="application/json" data-figure-spec="KEY">` or as a script beside the page (`data-figure-spec-src="URL"`, loaded when the figure comes near the viewport): the inline build plus the renderer (`plot_wasm()`) as base64, which makes the figures interactive (legend toggles, selection, read-out), with no network.

`sbmlsim_core.chart` builds the figures in python, pure python on numpy: a `Chart` of plots (`ChartPlot`, `ChartAxis`) whose curves, bands, bars, heat maps, contours, texts and colour bars take sequences, numpy arrays, quantities of pint and data arrays of xarray (both optional, read by duck typing), drawn with `chart.svg()`, `chart.png()` or `chart.save("figure.svg")`, see [Charts](https://matthiaskoenig.github.io/sbmlsim-core/chart/).

## Dependencies

The one runtime dependency of the wheel is [NumPy](https://numpy.org) (>=1.16.0, BSD-3-Clause). The wheel is built with [maturin](https://github.com/PyO3/maturin) and [PyO3](https://github.com/PyO3/pyo3) 0.30.1 with [rust-numpy](https://github.com/PyO3/rust-numpy) 0.30.0; it runs the models as native code and contains, among others:

| Dependency | Used for | Version | License |
| --- | --- | --- | --- |
| [SUNDIALS](https://github.com/LLNL/sundials) (CVODES, IDA) | the integrators | 7.9.0 | BSD-3-Clause |
| [SuiteSparse](https://github.com/DrTimothyAldenDavis/SuiteSparse) (AMD) | the fill-reducing ordering of the sparse direct solver of the integrators, ported to Rust (the solver itself is sbmlsim-core's own, MIT) | 7.14.1 (AMD 3.3.4) | BSD-3-Clause |
| [basin](https://github.com/jolars/basin) | the optimizers of a fit besides the trust region and the differential evolution | [4.2.1](https://github.com/jolars/basin/releases/tag/v4.2.1) | MIT OR Apache-2.0 |
| [rayon](https://github.com/rayon-rs/rayon) | the threads of a batch | 1.12.0 | MIT OR Apache-2.0 |
| [libm](https://github.com/rust-lang/compiler-builtins/tree/main/libm) | the portable math, the same bits on every platform | 0.2.16 | MIT |
| [charton](https://github.com/wangjiawen2013/charton), [resvg](https://github.com/linebender/resvg), [tiny-skia](https://github.com/linebender/tiny-skia) | the figures, SVG and PNG | 0.10.1, 0.51.0, 0.12.0 | Apache-2.0, Apache-2.0 OR MIT, BSD-3-Clause |
| Inter, Noto Sans Mono, Noto Sans Math | the fonts of the PNG | 4.001, 2.006, 2.001 | OFL-1.1 |
| [mimalloc](https://github.com/microsoft/mimalloc) | the allocator of the extension (not on macOS) | 2.3.2 | MIT |

The notices and license texts are in `THIRD_PARTY.md`, which the wheel carries; the README of the repository lists [every third-party crate of the wheel with its license](https://github.com/matthiaskoenig/sbmlsim-core#licenses-of-every-third-party-crate).

## License

MIT (`LICENSE`), the license of the code of sbmlsim-core, which the package declares. The third-party code of the wheel (above) keeps its own licenses; the wheel carries `THIRD_PARTY.md` with their notices and texts, as BSD-3-Clause, Apache-2.0, MIT and OFL-1.1 ask of a binary distribution.

Standalone ODE exports use `from sbmlsim_core import OdeSystem`. Read original SBML bytes or a path with `OdeSystem.from_sbml`, then `render("python")` or `write("model.md")`. Seven targets share the Rust generator; see [ODE source exports](https://matthiaskoenig.github.io/sbmlsim-core/odes/).

## SBML generation and manipulation

The `sbml` module provides the same `sbmlutils/1` interface as the lightweight sbmlutils-core wheel. No additional installation is needed for this interface.

```python
from sbmlsim_core import sbml

xml = sbml.build(
    {"id": "m", "parameters": [{"id": "k", "units": "second", "value": 2}]}
)
changed = sbml.edit(xml, [{"op": "set_parameter", "id": "k", "value": 3}])
assert sbml.inspect(changed)["parameters"][0]["value"] == 3
report = sbml.validate(changed)
```

Use `sbml.decode` for the supported authoring subset, `sbml.merge` to combine plain definitions and `sbml.summary` for counts. The validation report covers part of Level 3 Core and selected package checks. Use libSBML on final output.

`sbml.CompDocument` reads, edits, writes and flattens documents of the package `comp` through its object model: model definitions, submodels, ports, deletions and replacements. See [Model composition](https://matthiaskoenig.github.io/sbmlsim-core/comp/).
