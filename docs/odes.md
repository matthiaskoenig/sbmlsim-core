# ODE source exports

This page covers exporting the equations of an SBML model as source code or
documents. `sbmlsim-core` derives one equation system from SBML and renders it as
Python/NumPy, Diffrax/JAX, Julia, R, Markdown, LaTeX or Typst. The Rust crate
`sbmlsim-ode` owns the analysis, expression printers and templates, which Python,
the CLI and the browser WASM build share. Generation needs neither libSBML nor a
Python template engine.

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

`ODE_FORMATS` describes the formats, suffixes and supported options. Code formats
accept `simulator` (default `True`). Document formats accept `standalone`
(default `True`) and `symbols` (`"id"` or `"name"`). Unknown options and incorrect
types fail. Both Python and Diffrax use `.py`; choose Diffrax explicitly.

Pass original XML text, bytes or a path. Original bytes preserve double precision;
serializing a libSBML document first can round its values. A trusted file path
resolves local external `comp` documents in Rust. HTTP sources are never fetched.
Raw XML accepts only companions supplied explicitly:

```python
system = OdeSystem.from_sbml(
    Path("main.xml").read_bytes(),
    location="./models/main.xml",
    documents={"./parts/child.xml": Path("parts/child.xml").read_bytes()},
    max_expanded_elements=10000,
)
```

Source locations resolve within the supplied root. The source set is limited to
100 MiB and 1,000 documents. The expanded-model budget also applies to nested
submodels. The portable core performs no filesystem or network access.

`system.typeset(links)` returns linked LaTeX equations as JSON-compatible data;
callers may supply opaque symbol, local-parameter and metadata links.
`system.render_template(path, fmt="python")` renders a custom MiniJinja template
with the same target context and embedded format templates. A template has no
filesystem or interpreter access.

## Command line

```sh
sbmlsim-core export model.xml --format python --no-simulator -o model.py
sbmlsim-core export model.xml --format markdown --symbols name -o model.md
```

Without `-o`, the CLI prints the generated content. `--fragment` omits the document
preamble; `--no-simulator` omits the integration driver.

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

`exportOde` accepts source text or a BufferSource. Its options also include
`documents` (a mapping of source locations to XML strings), `location` and
`maxExpandedElements`. Reuse the compiler instance across exports. In an
interactive page, run generation in a worker so large models do not block input.
The module has no host imports and uses the same fixtures as the native bindings.

## Mathematical behavior

States retain their declared amount or concentration conventions. Concentration
states include dilution for changing compartments. Initial assignments, local
kinetic parameters, assignment and rate rules, functions and simultaneous event
assignments share one resolved plan across targets. Generated event drivers retain
trigger-time values, delays, priorities and compartment-size conversion.

Math and document exports retain algebraic residuals as `0 = f(...)` and complete
`delay(expression, duration)` calls. Algebraic structural matching prevents inferred
dilution equations from redetermining constrained species; algebraic compartment
sizes retain their symbolic derivatives in concentration balances. Other unsupported
constructs remain diagnostic entries alongside the equations. Executable exports
refuse constructs their generated solver cannot implement, including algebraic
rules and delay functions. The exports are independent of the `model/2`
simulation compiler and its amount-state convention.

The test fixtures hold 56 complete generated files, 14,672 executable expression
cases and a LaTeX and Typst math corpus; numerical tests run the generated Python
event and variable-compartment models against reference outputs.
