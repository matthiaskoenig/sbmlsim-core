# PEtab in the browser

The PEtab dashboard opens a [PEtab](https://petab.readthedocs.io) v2 problem in the page, links its tables to each other and fits it with the engine of sbmlsim-core.

<iframe src="petab_app/" title="PEtab dashboard" loading="lazy" style="width: 100%; height: 48rem; border: 1px solid var(--md-default-fg-color--lightest); border-radius: 6px;"></iframe>

[Open the dashboard on a page of its own](petab_app/index.html){ target="_blank" }

## What it does

Open one of the examples, or drop the files of your own problem: its YAML, its TSV tables and its SBML models, as files, a folder or a zip.

The tables show every id as a link: a name in a cell goes to the row which defines it, the id in its defining cell lists the rows of every table which use it, and back and forward retrace the way.

A fit runs from several starts at once, the nominal point and points drawn in the bounds, and draws the objective of every iteration of every start as it runs; a fit can be cancelled at any step.

The results are the best parameters within their bounds, every run with its status, the log-likelihood against the reference of an example, and the plots of the [fit report](fitplots.md):

- Optimization: the waterfall of the starts and the cost of every iteration of every start.
- Fit quality: goodness of fit, Bland-Altman, the weighted residuals and the cost per observable.
- Parameters and observables: the best fit within the bounds, and the data with the prediction of the best fit at the times of the measurements.

A plot expands to the full window (Escape closes it) and downloads as SVG and PNG, as the fit report lays it out. The plots take the noise of every observable from its observable table, so the residuals and the cost of a log-normal or log-laplace noise are the ones of the logarithms, which its sigma weights.

An empty field of the settings is the default of the engine, which the field shows: the trust region with the tolerances of the integrator, at least `1e-8`, and 100 iterations. Advanced shows every setting of the chosen optimizer: the tolerances of the cost, the step and the gradient, and of a differential evolution its population, its seed, the factor or the dither of its mutation, its crossover, the tolerances of its convergence and its polish.

## How it runs

Everything runs in the browser and no file leaves the machine.

The models are compiled by `compiler.wasm`, simulated by `engine.wasm` on a pool of workers, and every figure is a `figure/1` spec drawn by `plot.wasm`, as in the [JavaScript host](javascript.md).

A fit is `PetabProblem.fit` of the JavaScript host: the optimizers of `sbmlsim-fit` with the forward differences of the simulations, the fit of `sbmlsim-core petab --fit`.

A problem of PEtab v1 is refused; `petab.v2.petab1to2` of the Python package `petab` converts it.

## The examples

Boehm 2014 and Perelson 1996 are problems of the [PEtab benchmark collection](https://github.com/Benchmarking-Initiative/Benchmark-Models-PEtab), under BSD-3-Clause.

The hydrochlorothiazide problem is a whole-body model of sbmlsim under CC BY 4.0, its tables under MIT.

The ¹³C-methacetin breath test, midazolam and tirzepatide are the pharmacokinetic fits of [pkdb_models](https://github.com/matthiaskoenig/pkdb_models), their training data exported with `run_petab --portable` of pkpdsim at the adopted fit: oral, intravenous and oral, and subcutaneous doses. Their models are under CC BY-SA 4.0, their tables under MIT; the reference of each is the best log-likelihood of 10 starts in `sbmlsim_core.petab`.

Their files, READMEs and licenses are in `apps/petab-dashboard/examples/`.

## Building it

The dashboard is a Vue app in `apps/petab-dashboard/`, served with the runtime of a build of this repository:

```bash
cd apps/petab-dashboard
npm ci
npm run assets   # builds the command line and writes its runtime to public/runtime/
npm run dev
```

`npm test` runs its tests, against the engine and `plot.wasm` when the runtime is written; `npm run build && npm run check:browser` checks the built app in headless Chrome: a fit, the plots of its report, an expanded plot, the downloads, the dark theme and a narrow screen.
