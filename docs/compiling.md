# Compiling a model

The command line compiles an SBML file of any level and version into a model directory: `model.wasm`, the compiled model, and `model.json`, its description (`model/2`, see [Simulating](simulating.md#the-description-model2)).

```bash
sbmlsim-core compile model.xml -o model-dir            # target/release/sbmlsim-core of a build
cargo run -p sbmlsim-cli -- compile crates/host/tests/decay.xml -o decay-model
```

| option | what it does |
|---|---|
| `-o`, `--output <DIR>` | the directory to write `model.wasm` and `model.json` into |
| `--no-optimize` | skip the optimizer: the same results, a larger and slower module |
| `--no-parameter-jacobian` | omit the analytic parameter derivatives and their cached constants; forward sensitivities then use numerical parameter derivatives |
| `--driven <ID>,...` | drive these species, separated by commas or with the flag repeated (`--driven S_ext,P_ext` or `--driven S_ext --driven P_ext`); see [Driven species](semantics.md#driven-species) |
| `--cache-dir <DIR>` | reuse portable compiler artifacts for identical SBML, options and compiler sources |
| `--kernel` | write the [batched kernel](#a-batched-kernel) (`kernel.wasm` and `kernel.json`) instead; not combinable with `--no-optimize`, `--no-parameter-jacobian` or `--cache-dir` |

A driven species leaves the states and follows the path `ID__value + ID__slope * (time - driven__t_ref)` of three parameters wherever the math reads it (its concentration, or its amount with `hasOnlySubstanceUnits`); the state `ID__exchange` accumulates the amount the model gave to it (negative for what it took). In Rust this is `CompileOptions::driven` of `sbmlsim_compiler`; the description lists the species in `driven` ([`model/2`](simulating.md#the-description-model2)).

**The cache.** `sbmlsim-core compile model.xml -o model-dir --cache-dir .cache/models` caches the portable WebAssembly module and its description, before wasmtime compiles machine code. Entries include a fingerprint of the compiler sources and dependencies, carry checksums and are published atomically; a missing, corrupt or unavailable entry falls back to compilation. The cache holds no simulation state. Python has the same option, `compile_sbml(sbml, cache_dir=path)`; without it, compilation is uncached.

<svg class="core-diagram" viewBox="0 12 840 304" xmlns="http://www.w3.org/2000/svg" role="img"
     aria-label="A model of any SBML level and version goes into the compiler as it stands, prepared with prepare_model.py only for a flat L3V2 file. The compiler takes SBML core of every level, flattens the comp package and reads the uncertainties of the distrib package as annotation and its draws in initial assignments, and writes model.wasm, which imports the memory of the engine and the functions of mathlib and exports the contract model/2, and model.json, which describes the states and selections, the units as text and the Jacobian with the reason when it is not analytic. Another required package, a fast reaction, an unknown identifier, a cycle of assignment rules and a draw of distrib outside an initial assignment are refused, each named with the element which caused it.">
  <defs>
    <marker id="cp-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
      <path d="M 0 0 L 10 5 L 0 10 z" fill="currentColor"/>
    </marker>
  </defs>
  <g class="cd-step">
    <rect x="16" y="48" width="132" height="46" rx="6"/>
    <text x="82" y="70">any SBML</text>
    <text class="cd-sub" x="82" y="86">L1, L2, L3, comp</text>
  </g>
  <line x1="154" y1="71" x2="186" y2="71" marker-end="url(#cp-arrow)"/>
  <g class="cd-step">
    <rect x="192" y="48" width="150" height="46" rx="6"/>
    <text x="267" y="70">prepare_model.py</text>
    <text class="cd-sub" x="267" y="86">libsbml, optional</text>
  </g>
  <line x1="348" y1="71" x2="380" y2="71" marker-end="url(#cp-arrow)"/>
  <g class="cd-step">
    <rect x="386" y="48" width="132" height="46" rx="6"/>
    <text x="452" y="70">SBML core</text>
    <text class="cd-sub" x="452" y="86">any level, flat</text>
  </g>
  <line x1="524" y1="71" x2="556" y2="71" marker-end="url(#cp-arrow)"/>
  <g class="cd-step cd-active">
    <rect x="562" y="48" width="150" height="46" rx="6"/>
    <text x="637" y="70">compiler</text>
    <text class="cd-sub" x="637" y="86">crates/sbml</text>
  </g>
  <line x1="637" y1="100" x2="637" y2="148" marker-end="url(#cp-arrow)"/>
  <line x1="365" y1="124" x2="637" y2="124"/>
  <line x1="365" y1="124" x2="365" y2="148" marker-end="url(#cp-arrow)"/>
  <text class="cd-contract" x="652" y="118">model/2</text>
  <g class="cd-step">
    <rect x="240" y="154" width="250" height="88" rx="6"/>
    <text x="365" y="176">model.wasm</text>
    <text class="cd-sub" x="365" y="198">imports env.memory</text>
    <text class="cd-sub" x="365" y="216">imports math.*</text>
    <text class="cd-sub" x="365" y="234">exports model/2</text>
  </g>
  <g class="cd-step">
    <rect x="512" y="154" width="250" height="88" rx="6"/>
    <text x="637" y="176">model.json</text>
    <text class="cd-sub" x="637" y="198">states, selections</text>
    <text class="cd-sub" x="637" y="216">units as text</text>
    <text class="cd-sub" x="637" y="234">Jacobian, with a reason</text>
  </g>
  <text class="cd-label" x="16" y="258">refused, each with the element which caused it</text>
  <g class="cd-step">
    <rect x="16" y="266" width="808" height="42" rx="6"/>
    <text class="cd-sub" x="420" y="284">a required package (spatial, arrays, ...) &#183; a fast reaction</text>
    <text class="cd-sub" x="420" y="300">an unknown identifier &#183; a cycle of assignment rules &#183; a misplaced draw</text>
  </g>
</svg>

## Algebraic rules

Models with algebraic rules use SUNDIALS IDA. The compiler matches each equation to an eligible nonconstant variable and appends these unknowns to the state vector (`n_algebraic` of [the description](simulating.md#the-description-model2) is their count). Variables determined by assignment rules, rate rules or reactions keep their roles. An overdetermined algebraic system is a compile error. IDA integrates regular index-1 systems, whose algebraic equations have a nonsingular Jacobian with respect to the matched unknowns along the solution.

- Algebraic variables are determined by their constraints. Their SBML initial values are guesses for the consistency solve; changes and `preinit` target the independent variables.
- Constraints are solved before the initial output and event triggers, and after changes and event assignments. Initial assignments and species concentration conversions use the consistent algebraic values. Purely algebraic models are supported.
- Analytic and difference Jacobians and the dense and KLU linear solvers are available. IDA uses BDF regardless of the `stiff` setting of a request.

## What the compiler reads

The reader (`crates/sbml`) takes SBML core of every level and version (Level 1 Versions 1 and 2, Level 2 Versions 1 to 5, Level 3 Versions 1 and 2) and reads all of them into the Level 3 model, including the defaults of the older levels, their built-in units, `<stoichiometryMath>` and the infix formulas of Level 1. Nothing behind the reader knows the level of the file.

**Packages.**

- A package with `required="false"` (layout, render, fbc annotations, ...) is ignored.
- A package with `required="true"` is refused (`the required package spatial is not supported`), since a model read without what the package computes is another model. Exceptions are `comp`, which the reader [flattens](#composed-models), and `distrib`.
- `distrib` is read by its namespace URI, never by its prefix. Its uncertainties (`listOfUncertainties`, `uncertainty`, `listOfUncertParameters`, `uncertParameter`, `uncertSpan`: the whole package as libsbml implements it) only annotate the model and are ignored; the models of pkdb_models write one for every fitted parameter (profile likelihood confidence interval, Fisher information standard error, distribution of the draws). Any other element of the namespace is refused by name (`<drawFromDistribution> of the namespace ... is not supported`), so no element that computes is dropped; this includes `<distrib:drawFromDistribution>` of the drafts of the package.
- The `<csymbol>` of a distribution in a math (`http://www.sbml.org/sbml/symbols/distrib/normal`) is read: `uniform`, `normal`, `lognormal` and `exponential` in an initial assignment are draws from the seed of the request (see [Draws of distrib](simulating.md#draws-of-distrib)); every other distribution, and a draw outside an initial assignment, is refused by name.

**Units** pass through as text; nothing is computed with them. A unit definition becomes a unit expression that a registry such as pint parses (`0.001*mole*(60*second)**-1`), and the reader also keeps the units of a definition as written (kind, exponent, scale and multiplier of every `<unit>`), which a unit conversion of the model needs. The `units` of `model.json` are written as sbmlsim names them (`mmol/min`, see [Units](units.md)), with the unit libsbml derives for each kinetic law, for a Level 3 document. A document of an older level is named as read into Level 3, which is close to, but not, the libsbml conversion sbmlsim applies first (time `s` where sbmlsim has `second`, a species without units where sbmlsim has the predefined `substance`).

**Refusals and missing math.** An unsupported feature is refused with its element, and so is a model that is not valid SBML (an unknown identifier, a cycle of assignment rules). In the SBML Test Suite the only remaining refusals are fast reactions (see [Test suite](testsuite.md)). Missing math is handled as libroadrunner 2.11 handles it: a rule or an initial assignment without math is ignored, an event without a trigger is ignored, a delay or a priority without math is none; a kinetic law without math, a call of a function definition without math and an empty `<math>` are refused.

An `<apply>` whose only child is an `<apply>` is read as that child, as libSBML does (`Beer_MolBioSystems2014` of the PEtab benchmark collection has one); an `<apply>` whose operator is an `<apply>` with arguments (a higher-order function, which SBML MathML does not have) is refused.

**Size limits.** Compilation bounds function expansion, generated discontinuity roots and analytic derivatives before large intermediate expressions are built. Deep alias chains and expanding function substitutions are compile errors. Wide XOR conditions use sequential temporaries instead of duplicating the accumulated expression. If analytic differentiation exceeds its budget, `auto` uses the colored difference quotient and records the reason; an explicitly requested analytic Jacobian is refused. An explicitly requested difference quotient skips building analytic derivatives.

### Composed models

The reader flattens a composed model of the package `comp` into the SBML core model it means, as the package specification and libSBML's flattening describe:

- Every submodel is flattened first. The ids of its elements and unit definitions and its meta ids get the submodel id and two underscores as prefix (`sub__x`, `outer__inner__x`), the ids libSBML gives them; a local parameter keeps its own.
- A deletion removes its element. A replaced element is removed and every reference names its replacement; with a `conversionFactor`, a math reads the replacing element divided by the factor and an assignment assigns its math times the factor. A `replacedBy` gives the element of the submodel the id of the one it replaces.
- The time and extent of a submodel are converted by its `timeConversionFactor` and `extentConversionFactor`.
- A reference names an element by its id, meta id, unit or port, and an element of a nested submodel by a `<comp:sBaseRef>`.
- An external model definition is the document its `comp:source` names, relative to the naming document. `sbmlsim-core compile` and the PEtab problems read it beside the model; `sbmlsim_sbml::read_with` reads it through a caller function; `sbmlsim_sbml::flatten_comp` writes the flattened document as text. The compiler of a text alone has no file and refuses it.

The 125 cases of the comp package of the SBML Test Suite pass from their composed models (`sbmlsim-core testsuite --comp`, see [Test suite](testsuite.md)).

## What the compiler writes

`model.wasm` imports the memory of the engine (`env.memory`) and the functions of `mathlib.wasm` it calls (`math.*`), and exports the functions of `model/2`: defaults and initialization, the right hand side, the Jacobian, the root functions of the triggers and of the math discontinuities, the event functions, the selections and the vector sizes.

The expressions are emitted as written, without fast math, reassociation or constant folding (`q / 49` is one division by `49`), with the meaning libroadrunner gives every operator. The optimizer folds constants, applies only rewrites that are exact in binary64, and computes the parameter-only subexpressions once per parameter change (the constants of the model), so it gives the bits of the code as written.

The state vector is libroadrunner's: first the targets of rate rules in rule order, then every species that reactions change in species order. A species is stored as its amount (selection `S`; `[S]` is its concentration), except a concentration species that is the target of a rule, which stores its concentration, as in libroadrunner.

The Jacobian is analytic, on its sparsity pattern. A model whose math has an operator without a derivative the compiler writes gets the colored sparse difference quotient instead, computed by the engine, and the description names the operator and the element as the `reason`. The engine also falls back to it when an analytic Jacobian has a non-finite entry at a call (e.g. `sqrt(x)` at `x = 0`).

## A batched kernel

`--kernel` compiles the batched kernel of a model: the ODE model together with its integrator in one WebAssembly module (contract `kernel/2`). It is for a caller that advances many instances of one model at once, such as the cells of a tissue in a page, where a call per cell and step into `engine.wasm` would cost more than the step itself:

```bash
sbmlsim-core compile model.xml --kernel -o kernel-dir   # kernel.wasm and kernel.json
sbmlsim-core compile model.xml --kernel --driven S_ext,P_ext -o kernel-dir
```

The integrator is that of the [QFunction target](rust.md#the-qfunction-target): RODAS4 with its step control and first step, and a dense LU decomposition of the Jacobian. The kernel imports the memory of its caller (`env.memory`) and the mathlib functions it calls (`math.*`), as `model.wasm` does. Its three exports take byte offsets into that memory (each a multiple of 8) of `f64` arrays holding the values of the points one after the other:

| export | what it does |
|---|---|
| `sbmlsim_kernel_init(n, parameters, state) -> i32` | initializes `n` points at time 0. A parameter that is NaN is not given and gets its SBML value and its initial assignment (or the initial value of its assignment rule); every other one is fixed, like a `preinit` value. The states get their SBML values and initial assignments. Passing the parameters of an initialized engine reproduces its states; passing NaN for all but the parameters a caller changes reproduces its parameters as well. |
| `sbmlsim_kernel_advance(n, state, parameters, control, counts, context, scratch) -> i32` | RODAS4 step attempts for every point that is neither done nor failed, until it is done or failed, at most `attempts` per call; returns the number of failed points |
| `sbmlsim_kernel_assign(n, state, parameters, control) -> i32` | evaluates every assignment rule of each point, in dependency order, at the time of the point (its `t` in `control`) and its states, and writes each target into its slot in `parameters` (the parameters of `assigned_ids`), as `model_assign` does after a change: the values of outputs that are rule targets after an advance |

**Left to the caller.**

- A state change (such as `[S_ext]`) is not an argument of `init`: write the state after `init` (as an amount where the state is one, converted with its compartment). Initial assignments that read that state are not evaluated again.
- A parameter that is an assignment rule target and is given finite keeps its value in `parameters`, but the right hand side computes the rule, so the value does not affect the integration.
- `advance` leaves the rule targets in `parameters` unchanged, since the right hand side computes every rule it reads. To read such a target as an output (a rule of a state or of the time), call `assign` after `advance`. `assign` reads the states, the other parameters and the controls and writes only the rule targets (always parameters, never integrated states). A rule of parameters alone gives the value `init` gave.

**Driven species.** With `--driven` (`KernelOptions::driven` of `sbmlsim_compiler::compile_kernel`) the kernel drives the species as the model does: `kernel.json` lists them in its model description (`model.driven`) with the reference time parameter (`model.t_ref`), at indices of `parameter_ids` and `state_ids`. The drive goes through the parameters, so the arrays and exports are those of a kernel without driven species. Before an `advance`, write the path `X__value + X__slope * (t - driven__t_ref)` of every species into the parameters of each point and 0 into its accumulator `X__exchange`; after the `advance` the accumulator holds the amount exchanged over the interval. Every call recomputes the constants behind the parameters of every point, so a path, or any other parameter, may change between calls.

**Arrays.** `control` holds `t`, `h`, `done` and `failed` per point; `counts` the accepted steps and rejected step attempts (cumulative); `context` the five values `t1`, `rtol`, `atol`, `h_min` and `attempts` (the context of the QFunction); `scratch` `scratch_per_point` values per point, the work of the integrator.

The three functions return -1 and change nothing for invalid arguments: a negative `n`, a pointer that is not a multiple of 8, an array past the end of the memory, and, for `advance`, a context whose `t1` is not finite, whose `rtol`, `atol` or `h_min` is not finite and positive, or whose `attempts` is not a whole number of at least 1.

The kernel has no data segment and no global and never grows the memory, so one kernel serves any number of points in a memory the caller sizes. A point's steps depend only on the point: one call for all points and one call per point give the same bits. Points are advanced one after the other (no SIMD yet).

**`kernel.json`** is the description: the contract (`version`), the ids of the states and parameters of a point in order (`state_ids`, `parameter_ids`), the parameters `assign` writes in its dependency order (`assigned_ids`), the sizes of the control and counts of a point (4 and 2), `scratch_per_point`, and the model description (`model`, that of the C target).

The kernel refuses what the QFunction refuses, naming the feature: events, delays, algebraic rules, a model without states or without an analytic Jacobian. Its math is that of `model.wasm` with mathlib, so a point agrees with the QFunction of the C target within the integration tolerances (on the cell model of `testdata/models` by the same steps, states within about `1e-14` relative), not bitwise, since the C library computes the math functions differently in the last bits.

## Preparing a model

A model is compiled as it is. Where a flat L3V2 file is wanted, e.g. for the benchmark against roadrunner, `scripts/prepare_model.py` (libsbml, run with uv) writes one:

```bash
uv run scripts/prepare_model.py model.xml -o prepared.xml
sbmlsim-core compile prepared.xml -o model-dir
```

- `comp` is flattened with libsbml.
- The elements and annotations of `distrib` are stripped. Its uncertainties (`<distrib:listOfUncertainties>` of fitted parameters) are metadata and do not change a simulation. A distribution in a math (`normal(0, 1)` as a csymbol) is a draw, which roadrunner, the reference of the benchmarks, does not draw as the engine does, so such a model is refused with a non-zero exit, naming the element (`initialAssignment of x (normal)`).
- The model is converted to L3V2. The compiler does not need this, but it keeps prepared models comparable.
- The rest (non-required packages such as `fbc` and `layout`, notes, annotations) is kept.

With `--bench bench/models.toml` the script prepares every benchmark model from its `source` into its `sbml`, with the absolute tolerance of every state as roadrunner scales the scalar one (`<name>.atol.json`); see [Running the benchmark](benchmarks.md#running-the-benchmark-against-roadrunner).

## The compiler in a browser

The compiler crates (`sbmlsim-abi`, `sbmlsim-sbml`, `sbmlsim-ir`, `sbmlsim-codegen`, `sbmlsim-compiler`) do no file system or OS access, so they build for `wasm32-unknown-unknown`, which CI checks:

```bash
cargo build -p sbmlsim-compiler --target wasm32-unknown-unknown --release
```

`sbmlsim-wasm` (`crates/wasm`) is that build with a C ABI, `compiler.wasm` of the release, and `sbmlsim-core/compile` is its JavaScript host ([JavaScript](javascript.md#the-compiler)):

```js
import { createCompiler } from "sbmlsim-core/compile";

const compiler = await createCompiler({ compiler: compilerWasm });
const { wasm, description } = compiler.compile(sbmlText);
```

`compiler.compileKernel(sbmlText)` gives the [batched kernel](#a-batched-kernel), the bytes of `sbmlsim-core compile --kernel`, which `sbmlsim-core/kernel` instantiates ([JavaScript](javascript.md#the-batched-kernel)). Both take driven species like `--driven`: `compiler.compile(sbmlText, { driven: ["S_ext"] })` and `compiler.compileKernel(sbmlText, { driven: ["S_ext"] })`.

A page thus compiles a model of any level and version and runs it with the engine, without a server. The module is `sbmlsim-core/runtime/compiler.wasm` of the npm package, `compiler.wasm` of `sbmlsim-core runtime -o DIR`, and the key `compiler` of `sbmlsim_core.runtime_wasm()` in the Python package. The [live simulation](javascript.md#a-live-simulation-in-this-page) of this documentation compiles its SBML with it.
