# PEtab SciML

![PEtab SciML](images/petab-sciml/logo_light.png#only-light){ width="228" height="84" }
![PEtab SciML](images/petab-sciml/logo_dark.png#only-dark){ width="228" height="84" }

[PEtab SciML](https://petab-sciml.readthedocs.io/latest/format.html) connects neural networks to [PEtab v2](petab.md) models. A network can set an initial value, change a rate during integration or predict an observable. Rust reads the files, solves the SBML model and fits the parameters.

[Fit a decay model in your browser](https://petab.de/?example=sciml_decay) or [run a saved problem in Python](#fit-a-problem-in-python). To create a problem or edit its tables, see [PEtab SciML in sbmlsim](https://matthiaskoenig.github.io/sbmlsim/petab_sciml/).

## Support status

| Workflow | Supported in sbmlsim-core 0.104.0 |
| --- | --- |
| [Hybrid models](#hybrid-layers-and-limits) | Load a PEtab SciML 0.1.0 problem with one SBML model, network YAML and HDF5 arrays. Use network outputs for initial values, ODE dynamics or observables. |
| [Native CPU](#fit-a-problem-in-python) | Simulate, evaluate likelihoods and posteriors, fit parameters with priors, compute forward sensitivities and export weights to HDF5. |
| [Parameter settings](#parameter-settings-and-priors) | Set nominal values, bounds, scales, priors and estimation flags for a network, layer, array or individual element. |
| [Browser](#fit-in-a-browser) | Load and evaluate problems, fit with finite differences and download HDF5 weights using JavaScript and WebAssembly. |
| [Standalone prediction](#check-a-network-independently) | Run network inference with dense, convolution, pooling and normalization layers. Reuse fixed networks for initialization. |
| [Burn on CPU or CUDA](#larger-networks-with-burn) | Compute likelihood and posterior gradients for a dense initialization network. Integrate and differentiate batched neural ODEs with fixed-step RK4. |

The standard Python wheel includes CPU execution. Burn and CUDA require a native source build. With Burn, the SBML solver still runs on the CPU. In a browser, use matching versions of the JavaScript modules and WebAssembly runtime.

## Fit a problem in Python

```bash
pip install "sbmlsim-core>=0.104.0"
```

Download the [Lotka-Volterra example folder](https://github.com/matthiaskoenig/sbmlsim/tree/develop/examples/sciml/lotka_volterra) and run this code from its parent directory. Keep the relative paths in the YAML. The wheel uses NumPy for its array interface. It reads HDF5 directly, without h5py, SymPy or PyTorch.

```python
from pathlib import Path
from sbmlsim_core.petab import Problem

folder = Path("lotka_volterra")
problem = Problem.from_yaml(folder / "problem.yaml", parameter_jacobian=True)
print(problem.networks[0]["pattern"], problem.networks[0]["estimated"])
print(round(problem.llh(), 4))

fit = problem.fit({"algorithm": "lbfgsb", "max_iterations": 50})
print(fit["status"], round(fit["objective"], 4))
Path("fitted.hdf5").write_bytes(problem.network_arrays(fit["x"]))
```

The example has 51 estimated network elements and three model parameters. Expect `rhs 51` and an initial log likelihood near `33.0291`. Inspect the optimizer status before using the fitted parameters. Reuse the loaded problem across evaluations.

To replay a fit, copy the problem and replace its weight file entries in `extensions.sciml.array_files` with `fitted.hdf5`. The export includes fixed and fitted network values. Retain the input datasets. Set network nominal values to `array` and update fitted model parameters in the TSV using the order in `problem.parameters` and `fit["x"]`.

## Check a network independently

```python
from pathlib import Path
from sbmlsim_core.sciml import predict

folder = Path("lotka_volterra")
(y,) = predict(
    (folder / "net1.yaml").read_bytes(),
    [[1.0, 1.0]],
    (folder / "net1_ps.hdf5").read_bytes(),
)
print(round(float(y[0]), 6))  # 0.261352
```

Pass one input per placeholder in graph order. The result contains one array per output. Standalone inference supports a broader set of layers than hybrid fitting.

## Fit in a browser

For a ready-to-run example, open the [dashboard](https://petab.de/?example=sciml_decay), run the fit and choose **Weights** on the results page.

For your own application, serve the contents of the [npm package](javascript.md) under `./js/` and the example files under `./lotka_volterra/`. Run the following as a JavaScript module. Reading all files as bytes preserves the HDF5 data. Specify the main YAML because the network has its own YAML.

```js
import { createCompiler } from "./js/compile.mjs";
import { createRuntime } from "./js/loader.mjs";
import { openPetab } from "./js/petab.mjs";

async function bytes(path) {
  const response = await fetch(path);
  if (!response.ok) throw new Error(`${path} returned HTTP ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}

const compiler = await createCompiler({ compiler: await bytes("./js/runtime/compiler.wasm") });
const runtime = await createRuntime({
  engine: await bytes("./js/runtime/engine.wasm"),
  mathlib: await bytes("./js/runtime/mathlib.wasm"),
});
const names = [
  "problem.yaml", "lv.xml", "parameters.tsv", "experiments.tsv",
  "observables.tsv", "measurements.tsv", "mapping.tsv",
  "hybridization.tsv", "net1.yaml", "net1_ps.hdf5",
];
const files = Object.fromEntries(await Promise.all(
  names.map(async name => [name, await bytes("./lotka_volterra/" + name)])
));
const problem = await openPetab({ compiler, runtime, files, yaml: "problem.yaml" });
try {
  console.log((await problem.evaluate()).llh);
  const fit = await problem.fit({ algorithm: "lbfgsb", maxIterations: 50 });
  const weights = problem.networkArrays(fit.x);
  console.log(fit.status, fit.objective, weights.byteLength);
} finally {
  problem.close();
}
```

Browser fits use finite differences. Use a worker for long fits to keep the page responsive. The underlying `petab_open` request accepts a JSON header with `binary` pairs of file name and length followed by a zero byte and the concatenated files.

## Parameter settings and priors

The reader expands network weights into scalar parameters such as `net1__layer1__weight__0_1`. Map each PEtab parameter ID to the desired scope in the mapping table. More specific rows take precedence.

| Mapping target | Scope |
| --- | --- |
| `net1.parameters` | All trainable arrays of the network |
| `net1.parameters[layer1]` | One layer |
| `net1.parameters[layer1].weight` | One array |
| `net1.parameters[layer1].weight[0,1]` | One element, zero-based |

The selected row supplies the nominal value, bounds, estimation flag and prior. A numeric nominal replaces file values. Use `array` to take the original HDF5 value. Network weights default to linear coordinates. The reader accepts the legacy `parameterScale` column. Set a scale in `sbmlsim.parameters` by PEtab row ID or expanded element ID. The latter wins.

A group prior applies independently to each estimated element that uses the row. Fixed elements contribute no prior. A native fit includes priors automatically. Use `problem.evaluate()` for `llh`, `log_priors`, `log_prior` and `unnorm_log_posterior`. PEtab assigns a default uniform prior to a parameter without a distribution. An unbounded default uniform contributes `-inf` to the reported log prior. Fitting omits this constant.

`problem.fit_problem(jacobian="sensitivities")` requests forward sensitivities. The returned fit problem exposes residuals and the Jacobian in search coordinates. For the gradient of the log objective use `-jacobian.T @ residuals`. The evaluation counts simulations that needed central differences in `fallbacks`.

## Hybrid layers and limits

- **File formats.** Use PEtab SciML 0.1.0 with one SBML model, NN YAML and uncompressed numeric HDF5 datasets in PyTorch layout. Keep network IDs consistent between the YAML and HDF5 files. The engine does not execute framework code from PyTorch, Equinox or Lux.jl.
- **Hybrid execution.** Initial networks use SBML initial assignments. Dynamic networks use assignment rules shared by rate equations and observable formulas. The compiler supports Linear, ReLU, tanh, concatenation, simple Conv2d and flatten. Scalar expansion is limited to one million terms per network.
- **Activations, normalization and pooling.** The compiler accepts sigmoid, leaky ReLU, ReLU6, hardtanh, tanhshrink, softsign, SiLU, hardsigmoid, hardswish, inference-mode dropout, BatchNorm1d on vectors, BatchNorm2d on channel-first images and unpadded AvgPool2d with floor rounding and no divisor override. Batch normalization requires stored statistics. They remain fixed across HDF5 export and reload.
- **Fixed networks.** For other supported standalone layers, a pre-initialization graph can run once when all weights and array inputs are fixed across simulations. This does not cover changing inputs or a trainable layer in the right-hand side.
- **Inference.** Fits disable dropout. Standalone `predict(..., dropout_mean=True)` uses layer means for reference comparisons. It does not sample masks or update normalization statistics.

## Larger networks with Burn

The optional native features of `sbmlsim-python` are `burn` for CPU and `cuda` for CPU and CUDA. See [building from source](installation.md) for the prerequisites. Run `uvx maturin build --release --features burn` in the repository root or replace `burn` with `cuda` on a CUDA build host. Install the resulting wheel. Use `device="cpu"` for the Flex backend and `device="cuda:0"` for the first CUDA device. On a CUDA host, run the derivative check with `cargo test -p sbmlsim-burn --features cuda --test ode cuda_rk4_gradients -- --ignored`.

```python
from scipy.optimize import minimize
from sbmlsim_core.sciml import PetabObjective

objective = PetabObjective("problem.yaml", device="cpu")
fit = minimize(
    objective.value_and_grad,
    objective.nominal,
    jac=True,
    method="L-BFGS-B",
    bounds=objective.bounds,
)
```

This objective supports one sequential dense pre-initialization network with scalar table inputs, outputs targeting the model, no condition changes and constant noise. `value_and_grad(x)` includes priors on model parameters, inputs and weights when `has_priors` is true. Use `bounds` for posterior fitting. Use `value_and_grad(x, include_priors=False)` and `likelihood_bounds` to fit only the observations. The optimization example above uses SciPy as an optional external optimizer. The CPU solver differentiates with respect to the network outputs and direct model parameters. Burn multiplies the output gradients by the network Jacobian in reverse mode. This avoids integrating a sensitivity system per network weight. The SBML simulation stays on CPU.

For a pure neural ODE, `sbmlsim_core.sciml.Network.integrate` solves `dx/dt = NN(x)` for a batch on one device. The dense network must have matching input and output widths. `ode_loss_and_grad` differentiates the mean squared trajectory error through fixed-step RK4. Memory grows with the number of steps. Check convergence by increasing `substeps` and use the adaptive solver for stiff systems.

```python
import numpy as np
from sbmlsim_core.sciml import Network

net = Network(1, [(1, "linear")], device="cpu")
t = np.linspace(0, 1, 11)
x = np.array([[1.0], [2.0]])
target = np.exp(-t[:, None, None]) * x
loss, dx, dw = net.ode_loss_and_grad(x, t, target, weights=[0.0, 0.0], substeps=2)
```
