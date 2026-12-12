# PEtab in the browser

The PEtab dashboard opens a [PEtab](https://petab.readthedocs.io) v2 problem in the page, links its tables to each other, fits it with the engine of sbmlsim-core and analyses the identifiability and the sensitivity of its parameters.

<iframe src="petab_app/" title="PEtab dashboard" loading="lazy" style="width: 100%; height: 48rem; border: 1px solid var(--md-default-fg-color--lightest); border-radius: 6px;"></iframe>

[Open the dashboard on a page of its own](petab_app/index.html){ target="_blank" }

## What it does

Open one of the examples, a problem of the [PEtab benchmark collection](#the-petab-benchmark-collection), or drop the files of your own problem: its YAML, its TSV tables, its SBML models and its README, as files, a folder or a zip. The query of the page links to an example or a problem of the collection, e.g. [`?example=midazolam_iv_po`](petab_app/index.html?example=midazolam_iv_po){ target="_blank" } or [`?benchmark=Bachmann_MSB2011`](petab_app/index.html?benchmark=Bachmann_MSB2011){ target="_blank" }, which the page opens; the address follows the problem which is open. "Open another" in the header goes back to the choice of a problem.

An open problem is one page across the width of the window: its overview and its tables. The overview is its README (or the description of the collection), its reference and license, where its files come from, and its counts: the observables, experiments, conditions and measurements, the estimated and the fixed parameters, and the species, reactions, compartments, parameters and events of its models, read from their SBML.

The tables (measurements, observables, parameters, experiments, conditions, mappings and the ids of the model, whichever the problem has) are tabs with their row counts below the overview, sortable by every column. They show every id as a link: a name in a cell goes to the row which defines it, the id in its defining cell lists the rows of every table which use it, and back and forward retrace the way.

One search above both (`/` goes to it) filters the overview and every table at once: the passages of the README and the rows of every table which hold all its words, the count of the matching rows on the tab of every table, the words marked where they are. Clearing it gives everything back. It searches the rows as the typing pauses, and a table draws its first 300 rows with more on request, so a problem of tens of thousands of measurements stays quick.

A fit runs from several starts at once, the nominal point and points drawn in the bounds, and draws the objective of every iteration of every start as it runs; a fit can be cancelled at any step.

The results are the best parameters within their bounds, every run with its status, the log-likelihood against the reference of an example, and the plots of the [fit report](fitplots.md):

- Optimization: the waterfall of the starts and the cost of every iteration of every start.
- Fit quality: goodness of fit, Bland-Altman, the standardized residuals per observable and per error group, and the cost per observable.
- Parameters and observables: the best fit within the bounds, and the data with the prediction of the best fit as a curve of every experiment, at the times of the measurements where the prediction fails.

A plot expands to the full window (Escape closes it) and downloads as SVG and PNG, as the fit report lays it out. The plots take the noise of every observable from its observable table, so the residuals and the cost of a log-normal or log-laplace noise are the ones of the logarithms, which its sigma weights.

**Noise parameters.** A parameter which only the noise formulas of the observables or the noise parameters of the measurements use, such as the `log10_sd_*` of Boehm, is a noise parameter. The parameter tables, the best fit, the Fisher information, the profiles and the elementary effects mark it with a badge. An error model which sbmlsim exports (`ErrorModel`, e.g. `sqrt(sd^2 + sigma_s__<group>^2)` with log-normal noise) names its kind and its group in the extension `sbmlsim` of the YAML, and the badge shows both. The results list every error group with its noise parameters at the best fit and its standardized residuals `r = (y - f) / sd`, of `ln y` and `ln f` for a log-normal or log-laplace noise. The sd is the σ the engine evaluates at the best fit, the estimated noise parameters included, and `sqrt(2) σ` for a laplace noise, whose σ is its scale, so the root mean square of `r` is near 1 where the noise fits the scatter of the data. Where a group holds the noise of several observables, a box plot shows the residuals per error group.

Identifiability analyses a point, the best fit or the nominal values before a fit, and says which: the Fisher information with the standard error and the normal interval of every parameter, flagging the ones the data determine poorly or not at all, its rank, and the correlations of the parameters.

The profile likelihood of chosen parameters at that point draws every point as it is walked, and gives the interval and the identifiability of every parameter at the confidence level; a profile can be cancelled at any point, which keeps its points.

Sensitivity gives the global sensitivity of the objective and of chosen observables over the bounds of the parameters, uniform on the scale of the fit: the first order and total indices of Sobol, or the elementary effects of Morris as a plot and a table per output, with the points whose simulations failed; a panel says so when its output does not vary over the samples.

The analyses keep their results while the tabs change; a new fit drops the Fisher information and the profiles of the point before, another problem drops every analysis.

An empty field of the settings is the default of the engine, which the field shows: the trust region with the tolerances of the integrator, at least `1e-8`, and 100 iterations. Advanced shows every setting of the chosen optimizer: the tolerances of the cost, the step and the gradient, and of a differential evolution its population, its seed, the factor or the dither of its mutation, its crossover, the tolerances of its convergence and its polish.

## How it runs

Everything runs in the browser. Your own problem never leaves the machine: its files are read by the page. A problem of the benchmark collection is downloaded when it is opened, from GitHub or from this site (see below); the examples come with the page.

The models are compiled by `compiler.wasm`, simulated by `engine.wasm` on a pool of workers, and every figure is a `figure/1` spec drawn by `plot.wasm`, as in the [JavaScript host](javascript.md).

A fit is `PetabProblem.fit` of the JavaScript host: the optimizers of `sbmlsim-fit` with the forward differences of the simulations, the fit of `sbmlsim-core petab --fit`.

The analyses are [the analyses at a point](petab.md#analyses-at-a-point) of the same host (`profile`, `fisher`, `sensitivity` and `predict`), in the worker of the fit with their simulations on its pool, and their plots are `profiles`, `correlation` and `sensitivity` of the [fit plots](fitplots.md).

A problem of PEtab v1 is refused; `petab.v2.petab1to2` of the Python package `petab` converts it.

## The examples

Boehm 2014 and Perelson 1996 are problems of the [PEtab benchmark collection](https://github.com/PEtab-dev/petab-benchmark-problems), under BSD-3-Clause.

The hydrochlorothiazide problem is a whole-body model of sbmlsim under CC BY 4.0, its tables under MIT.

The ¹³C-methacetin breath test, midazolam and tirzepatide are the pharmacokinetic fits of [pkdb_models](https://github.com/matthiaskoenig/pkdb_models), their training data exported with `run_petab --portable` of pkpdsim at the adopted fit: oral, intravenous and oral, and subcutaneous doses. Their models are under CC BY-SA 4.0, their tables under MIT; the reference of each is the best log-likelihood of 10 starts in `sbmlsim_core.petab`. The estimated error model of midazolam is two of its studies, exported by sbmlsim with `ErrorModel(kind="log")`: five parameters of the model and the noise parameters `sigma_s` of midazolam and 1-hydroxymidazolam in plasma.

Their files, READMEs and licenses are in `apps/petab-dashboard/examples/`.

## The PEtab benchmark collection

The page lists the 35 problems of the [PEtab benchmark collection](https://github.com/PEtab-dev/petab-benchmark-problems) (BSD-3-Clause) at the commit `c44d5ede` which the tests of `crates/petab` pin, searchable by their id, journal and description and filtered by their outcome. Each shows its counts and the size of its model, and its outcome in those tests: Verified (28) where its simulations and its log-likelihood agree with the collection and AMICI, Differs (6) where they do not, with the reason of the baseline, and Not tested for `Froehlich_CellSystems2018`, which the tests leave out (9169 experiments) and which is not converted, so it cannot be opened.

The dashboard reads PEtab v2 only, and the collection has two problems in PEtab v2 (`Boehm_JProteomeRes2014` and `Schwen_PONE2014`): those are downloaded from `raw.githubusercontent.com` at the commit. The other 32 are in PEtab v1 there; they are the conversions of sbmlsim which the tests run (`uv run scripts/petab_benchmark.py download`), which the build of the documentation serves beside the page.

The index of the list, `apps/petab-dashboard/benchmark/index.json`, is written by `uv run scripts/petab_benchmark.py index` from the downloaded collection and the baseline of the tests, and committed.

## Building it

The dashboard is a Vue app in `apps/petab-dashboard/`, served with the runtime of a build of this repository:

```bash
cd apps/petab-dashboard
npm ci
npm run assets   # builds the command line and writes its runtime to public/runtime/
npm run dev
```

`npm run assets` also copies the converted problems of the benchmark collection into `public/benchmark/` from the download of `uv run scripts/petab_benchmark.py download` (`npm run assets -- --benchmark-only` copies only them); without the download the page lists them and says that this build has no conversions. The build of the documentation requires them (`PETAB_DASHBOARD_REQUIRE_BENCHMARK=1`).

`npm test` runs its tests, against the engine and `plot.wasm` when the runtime is written; `npm run build && npm run check:browser` checks the built app in headless Chrome: the page of a problem and its search, a fit, the plots of its report, an expanded plot, the downloads, the dark theme, a narrow screen, and the Fisher information, two profiles, the Sobol indices and the elementary effects of Morris of small designs at the best fit.
