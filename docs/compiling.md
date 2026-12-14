# Compiling a model

The command line compiles an SBML file of any level and version into a model directory: `model.wasm`, the compiled model, and `model.json`, its description (`model/2`, see [Simulating](simulating.md#the-description-model2)).

```bash
sbmlsim-core compile model.xml -o model-dir            # target/release/sbmlsim-core of a build
cargo run -p sbmlsim-cli -- compile crates/host/tests/decay.xml -o decay-model
```

| option | what it does |
|---|---|
| `-o`, `--output <DIR>` | directory for `model.wasm` and `model.json` |
| `--no-optimize` | skip the optimizer: same results, larger and slower module |
| `--no-parameter-jacobian` | omit analytic parameter derivatives; forward sensitivities then use numerical ones |
| `--driven <ID>,...` | drive these species (`--driven S_ext,P_ext` or the flag repeated); see [Driven species](semantics.md#driven-species) |
| `--cache-dir <DIR>` | reuse compiled modules for identical SBML, options and compiler |
| `--kernel` | write the [batched kernel](#a-batched-kernel) (`kernel.wasm`, `kernel.json`) instead; not combinable with `--no-optimize`, `--no-parameter-jacobian` or `--cache-dir` |

**The cache.** `--cache-dir` (Python: `compile_sbml(sbml, cache_dir=path)`) caches the portable module and its description. A missing or corrupt entry falls back to compilation.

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

Models with algebraic rules use IDA (BDF, whatever the `stiff` setting). The compiler matches each equation to a nonconstant variable and appends these unknowns to the state vector (`n_algebraic` of [the description](simulating.md#the-description-model2)). Variables determined by assignment rules, rate rules or reactions keep their roles. An overdetermined system is a compile error. IDA integrates regular index-1 systems.

- SBML initial values of algebraic variables are guesses for the consistency solve; changes and `preinit` target the independent variables.
- Constraints are solved before the initial output and event triggers, and after changes and event assignments. Purely algebraic models are supported.
- Analytic and difference Jacobians and the dense and sparse solvers are available.

## What the compiler reads

SBML core of every level and version (L1V1-2, L2V1-5, L3V1-2) with the defaults and built-in units of older levels, `<stoichiometryMath>` and Level 1 infix formulas.

**Packages.**

- `required="false"` (layout, render, ...): ignored.
- `fbc` of every version, required or not: read for a flux balance solver and ignored by the simulation, so a model compiles to what it compiles to without it. The flux bounds of version 1, elements of the model rather than attributes of the reaction, are read as well; a solver which takes the bounds from the reactions refuses them (`Fbc::check_for_solver` of `sbmlsim-sbml`). An element of the namespace the package does not have is refused by name.
- `required="true"`: refused (`the required package spatial is not supported`), except `comp`, which is [flattened](#composed-models), `distrib` and `fbc`.
- `distrib` uncertainties (`listOfUncertainties` and its children) are ignored annotations. Any other element of the namespace is refused by name, including `<distrib:drawFromDistribution>` of the drafts.
- A distribution `<csymbol>` in math: `uniform`, `normal`, `lognormal` and `exponential` in an initial assignment are draws from the seed of the request ([Draws of distrib](simulating.md#draws-of-distrib)); other distributions, and draws outside an initial assignment, are refused by name.

**Units** pass through as text, nothing is computed with them. A unit definition becomes an expression a registry such as pint parses (`0.001*mole*(60*second)**-1`); the `<unit>` parts are also kept as written. The `units` of `model.json` are named as sbmlsim names them (`mmol/min`, see [Units](units.md)), with the unit libsbml derives for each kinetic law of a Level 3 document. Older levels are named as read into Level 3 (time `s` where sbmlsim has `second`, a species without units where sbmlsim has `substance`).

**Refusals and missing math.** Unsupported features and invalid SBML (an unknown identifier, a cycle of assignment rules) are refused, naming the element. In the [SBML Test Suite](references.md#sbmltestsuite) only fast reactions are refused ([Test suite](testsuite.md)). Missing math follows libroadrunner:

| missing | result |
|---|---|
| math of a rule or initial assignment, trigger of an event | element ignored |
| math of a delay or priority | none |
| math of a kinetic law or a called function definition, empty `<math>` | refused |

An `<apply>` whose only child is an `<apply>` is read as that child; one whose operator is an `<apply>` with arguments is refused.

**Size limits.** Function expansion, discontinuity roots and analytic derivatives are bounded; deep alias chains and expanding substitutions are compile errors. If analytic differentiation exceeds its budget, `auto` uses the colored difference quotient and records the reason; an explicitly requested analytic Jacobian is refused.

### Composed models

A `comp` model ([Smith et al. 2015](references.md#smith2015)) is flattened into the core model it means, as libSBML ([Bornstein et al. 2008](references.md#bornstein2008)) flattens it:

- Ids and meta ids of a submodel get its id and two underscores as prefix (`sub__x`, `outer__inner__x`); local parameters keep theirs.
- A deletion removes its element. A replaced element is removed and references name its replacement; with a `conversionFactor`, math reads the replacement divided by the factor and an assignment assigns its math times the factor. `replacedBy` gives the submodel element the replaced id.
- `timeConversionFactor` and `extentConversionFactor` convert time and extent of a submodel.
- References name an element by id, meta id, unit or port; a nested element by `<comp:sBaseRef>`.
- An external model definition is read from `comp:source`, relative to the naming document, by `sbmlsim-core compile` and PEtab problems; `sbmlsim_sbml::read_with` reads it through a caller function, `sbmlsim_sbml::flatten_comp` writes the flattened document. Compiling a text alone refuses it.

All 125 comp cases of the SBML Test Suite pass (`sbmlsim-core testsuite --comp`).

## What the compiler writes

`model.wasm` imports the engine memory (`env.memory`) and the `mathlib.wasm` functions it calls (`math.*`), and exports `model/2`: initialization, right hand side, Jacobian, root functions of triggers and discontinuities, event functions, selections and sizes. Math is emitted as written, with libroadrunner's meaning of every operator; the optimizer applies only rewrites exact in binary64, so results do not change.

The state vector is libroadrunner's: targets of rate rules in rule order, then species changed by reactions in species order. A species is stored as its amount (selection `S`; `[S]` is its concentration), except a concentration species that is a rule target.

The Jacobian is analytic and sparse. Without a derivative for an operator, the engine uses the colored sparse difference quotient and the description names the operator and element as `reason`. The engine also falls back to it when the analytic Jacobian has a non-finite entry (`sqrt(x)` at `x = 0`).

## A batched kernel

`--kernel` compiles the ODE model together with its integrator into one module (contract `kernel/2`), for advancing many instances of one model at once, such as the cells of a tissue:

```bash
sbmlsim-core compile model.xml --kernel -o kernel-dir   # kernel.wasm and kernel.json
sbmlsim-core compile model.xml --kernel --driven S_ext,P_ext -o kernel-dir
```

The integrator is that of the [QFunction target](rust.md#the-qfunction-target): RODAS4 with a dense LU. The kernel imports `env.memory` and `math.*`. Its exports take byte offsets (multiples of 8) of `f64` arrays holding the points one after the other:

| export | what it does |
|---|---|
| `sbmlsim_kernel_init(n, parameters, state) -> i32` | initializes `n` points at time 0. A NaN parameter gets its SBML value and initial assignment (or the initial value of its assignment rule); others are fixed, like `preinit`. States get SBML values and initial assignments. |
| `sbmlsim_kernel_advance(n, state, parameters, control, counts, context, scratch) -> i32` | step attempts for every point neither done nor failed, at most `attempts` per call; returns the number of failed points |
| `sbmlsim_kernel_assign(n, state, parameters, control) -> i32` | evaluates every assignment rule at the point's `t` and states, writing the targets (`assigned_ids`) into `parameters` |

| array | per point |
|---|---|
| `control` | `t`, `h`, `done`, `failed` |
| `counts` | accepted steps, rejected attempts (cumulative) |
| `context` | five values in all: `t1`, `rtol`, `atol`, `h_min`, `attempts` |
| `scratch` | `scratch_per_point` values |

- A state change (such as `[S_ext]`) is written after `init`, as an amount where the state is one; initial assignments reading it are not evaluated again.
- `advance` leaves rule targets in `parameters` unchanged; call `assign` to read them as outputs. A finite value given for a rule target does not affect integration.
- **Driven species** (`--driven`, `KernelOptions::driven`) are listed as `model.driven` with `model.t_ref` in `kernel.json`. Before an `advance`, write each species' path parameters and 0 into `X__exchange`; after it, the accumulator holds the amount exchanged. Any parameter may change between calls.
- All exports return -1 and change nothing for a negative `n`, a misaligned pointer, an array past the memory end, or (for `advance`) a non-finite `t1`, a non-positive or non-finite `rtol`, `atol` or `h_min`, or `attempts` not a whole number of at least 1.
- The kernel never grows memory: it serves any number of points in a memory the caller sizes. One call for all points or one per point give the same bits.

**`kernel.json`**: `version`, `state_ids`, `parameter_ids`, `assigned_ids` (in dependency order), control and counts sizes (4 and 2), `scratch_per_point`, and `model` (the C target description).

The kernel refuses what the QFunction refuses, naming the feature: events, delays, algebraic rules, a model without states or without an analytic Jacobian. It agrees with the QFunction of the C target within integration tolerances, not bitwise.

## Preparing a model

A model is compiled as it is. Where a flat L3V2 file is wanted, e.g. for the benchmark against roadrunner, `scripts/prepare_model.py` writes one:

```bash
uv run scripts/prepare_model.py model.xml -o prepared.xml
sbmlsim-core compile prepared.xml -o model-dir
```

- `comp` is flattened with libsbml.
- `distrib` elements and annotations are stripped; a distribution in math is refused with a non-zero exit, naming the element (`initialAssignment of x (normal)`).
- The model is converted to L3V2; everything else (`fbc`, `layout`, notes, annotations) is kept.

`--bench bench/models.toml` prepares every benchmark model, with per-state absolute tolerances (`<name>.atol.json`); see [Running the benchmark](benchmarks.md#running-the-benchmark-against-roadrunner).

## The compiler in a browser

The compiler builds for `wasm32-unknown-unknown` as `compiler.wasm`, and `sbmlsim-core/compile` is its JavaScript host ([JavaScript](javascript.md#the-compiler)):

```js
import { createCompiler } from "sbmlsim-core/compile";

const compiler = await createCompiler({ compiler: compilerWasm });
const { wasm, description } = compiler.compile(sbmlText);
```

`compiler.compileKernel(sbmlText)` gives the [batched kernel](#a-batched-kernel), which `sbmlsim-core/kernel` instantiates ([JavaScript](javascript.md#the-batched-kernel)). Both take `{ driven: ["S_ext"] }`.

The module is `sbmlsim-core/runtime/compiler.wasm` of the npm package, `compiler.wasm` of `sbmlsim-core runtime -o DIR`, and the key `compiler` of `sbmlsim_core.runtime_wasm()` in Python. The [live simulation](javascript.md#a-live-simulation-in-this-page) of this documentation uses it to compile and run a model without a server.
