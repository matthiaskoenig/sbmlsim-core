# ODE source exports

This page covers exporting the equations of an SBML model as Python/NumPy, Diffrax/JAX, Julia, R, Markdown, LaTeX or Typst. Python, the CLI and the browser build share one implementation; generation needs neither libSBML nor a Python template engine.

## Python

```python
from pathlib import Path
from sbmlsim_core import ODE_FORMATS, OdeSystem

system = OdeSystem.from_sbml(Path("model.xml"))
code = system.render("python", simulator=False)
system.write("model.py")
system.write("model_jax.py", fmt="diffrax")
system.write("model.md", symbols="name", standalone=False)
```

`ODE_FORMATS` describes the formats, suffixes and supported options. Code formats accept `simulator` (default `True`). Document formats accept `standalone` (default `True`) and `symbols` (`"id"` or `"name"`). Unknown options and wrong types fail. Python and Diffrax both use `.py`; choose Diffrax explicitly.

Pass XML text, bytes or a path. Original bytes keep double precision; serializing a libSBML document first can round values. A file path resolves local external `comp` documents; HTTP sources are never fetched. Raw XML accepts only companions supplied explicitly:

```python
system = OdeSystem.from_sbml(
    Path("main.xml").read_bytes(),
    location="./models/main.xml",
    documents={"./parts/child.xml": Path("parts/child.xml").read_bytes()},
    max_expanded_elements=10000,
)
```

Source locations resolve within the supplied root. The source set is limited to 100 MiB and 1,000 documents; the expanded-model budget also applies to nested submodels.

`system.typeset(links)` returns linked LaTeX equations as JSON-compatible data; callers may supply opaque symbol, local-parameter and metadata links. `system.render_template(path, fmt="python")` renders a custom MiniJinja template with the same context and embedded format templates. A template has no filesystem or interpreter access.

## Command line

```sh
sbmlsim-core export model.xml --format python --no-simulator -o model.py
sbmlsim-core export model.xml --format markdown --symbols name -o model.md
```

Without `-o`, the CLI prints the content. `--fragment` omits the document preamble; `--no-simulator` omits the integration driver.

## Browser and Node

```javascript
import { createCompiler } from "sbmlsim-core/compile";

const bytes = await fetch("compiler.wasm").then(response => response.arrayBuffer());
const compiler = await createCompiler({ compiler: bytes });
const file = compiler.exportOde(await sourceFile.arrayBuffer(), "diffrax", {
  simulator: false,
});
// file.filename and file.content are ready to save or display.
```

`exportOde` accepts source text or a BufferSource. Options also include `documents` (source locations to XML strings), `location` and `maxExpandedElements`. Reuse the compiler across exports; in a page, run it in a worker so large models do not block input.

## Mathematical behavior

States keep their declared amount or concentration convention; concentration states include dilution for changing compartments. Generated event drivers keep trigger-time values, delays, priorities and compartment-size conversion.

Math and document exports keep algebraic residuals as `0 = f(...)` and `delay(expression, duration)` calls; other unsupported constructs appear as diagnostic entries. Executable exports refuse constructs their solver cannot run, including algebraic rules and delay functions. The exports are independent of the `model/2` simulation compiler.
