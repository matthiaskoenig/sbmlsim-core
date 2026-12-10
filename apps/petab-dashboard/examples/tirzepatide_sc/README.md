# Tirzepatide, subcutaneous

The training problem of the pharmacokinetic fit (`PK`) of the model `tirzepatide` of [pkdb_models](https://github.com/matthiaskoenig/pkdb_models): the GIP/GLP-1 receptor agonist tirzepatide, single and repeated subcutaneous doses: the absorption from the depot, the distribution with albumin and the metabolites in plasma, urine and feces.

| | |
| --- | --- |
| source | `pkdb_models.models.tirzepatide`, fit problem `PK`, its training data |
| values | the adopted fit `PK_20261019_095941__4f772` |
| data | 268 measurements of 6 studies: Coskun2018, Feng2023, Furihata2022, Martin2024, Urva2021, Urva2022 |
| parameters | 6 estimated |
| reference | log-likelihood 2716.0025, the best of 10 starts of the trust region in `sbmlsim_core.petab` |

## What PEtab does not express

The export writes every fit mapping of the training data; it skipped none. Its gaps are `units` (extension), `fit-settings` (extension), `weights` (lossy), `output-times` (lossy), `selections` (lossy), explained in [The export](#the-export) below. The extension `sbmlsim` of `problem.yaml` carries the settings of the fit and is not required (`--portable`), so the dashboard fits the log-likelihood of PEtab and not the weighted least squares of the fit in pkdb_models. Every measurement has the standard deviation of its data as its noise.

The validation data of the fit are a problem of their own, which the example leaves out.

## License

See `LICENSE.md`.

## Regenerating

With pkdb_models at `be28e6933` (pkpdsim 0.64.0, sbmlsim 0.73.0):

```bash
run_petab pkdb_models.models.tirzepatide --subset PK --portable -o petab
cp petab/PK/training/problem.yaml petab/PK/training/*.tsv petab/PK/training/*.xml .
```

`run_petab` writes this problem at the values of the adopted fit; the README it writes is the section below.

## The export

The training problem of the fit `PK_20261019_095941__4f772`: its training data, the data the fit optimizes, and its parameters to estimate, as a problem of [PEtab v2](https://petab.readthedocs.io), written by `sbmlsim.fit.petab_v2` of [sbmlsim](https://github.com/matthiaskoenig/sbmlsim) 0.73.0. This file describes the problem, the data it holds and does not hold and what PEtab does not express about the fit; it is no part of the problem.

A fit is written as two problems: the training problem, which a tool fits, and the validation problem, which a tool evaluates at the values of the fit. PEtab v2 has no collection of problems in one YAML file (PEtab v1 had `problems`), so they are two problems with their own files: the validation problem `../validation`.

### The fit problem

|  |  |
| --- | --- |
| fit | `PK_20261019_095941__4f772` |
| problem | training |
| parameter values | the best parameters of the fit `PK_20261019_095941__4f772` |
| objective | weighted least squares (`least_squares`) |
| residual | `NORMALIZED` |
| loss function | `LINEAR` |
| weighting of the curves | `MAPPING, POINTS` |
| weighting of the points | `ERROR_WEIGHTING` |
| weight of a count per row | `smallest` |
| data at a change | `before` |
| parameter scale | `LOG10` |
| experiments | 25 PEtab experiments of 6 collections of fit mappings |
| observables | 27 of 27 fit mappings |
| measurements | 268 |
| parameters | 6 of the fit, 6 estimated |
| extension `sbmlsim` | not required |

The settings of the fit are `settings` of the extension `sbmlsim`. The parameters of the fit with their bounds and the values the problem starts from, the `nominalValue` of `parameters.tsv`, in the units of the model:

| parameter | target | unit | lower bound | upper bound | value | estimated |
| --- | --- | --- | --- | --- | --- | --- |
| `Ksc_tir` | `Ksc_tir` | 1/min | 0.0002 | 0.01 | 0.00142502 | yes |
| `TIR2TM_k` | `TIR2TM_k` | l/min | 0.0002 | 0.003 | 0.000633701 | yes |
| `Kp_tir` | `Kp_tir` | dimensionless | 0.005 | 0.5 | 0.0355472 | yes |
| `Kp_tm` | `Kp_tm` | dimensionless | 0.01 | 10 | 0.1469 | yes |
| `KI__TMEX_f` | `KI__TMEX_f` | dimensionless | 0.0001 | 1 | 0.0121644 | yes |
| `LI__TMBEX_k` | `LI__TMBEX_k` | 1/min | 1e-06 | 0.01 | 0.000384447 | yes |

### Files

| file | content |
| --- | --- |
| `problem.yaml` | the problem: its files and the extension `sbmlsim` |
| `tirzepatide_body_flat.xml` | the model `model` (SBML) |
| `conditions.tsv` | the conditions, the changes of the periods of the experiments |
| `experiments.tsv` | the experiments, a period per start and change of a simulation |
| `observables.tsv` | the observables, one per fit mapping, named `<experiment>.<mapping>`, with the noise model |
| `measurements.tsv` | the data of the fit mappings in the units of the model |
| `parameters.tsv` | the parameters with their bounds and nominal values |
| `README.md` | this description |

### Data

The problem has the data of 27 fit mappings with 268 measurements, by what the fit does with them:

| kind | fit mappings | measurements | the fit |
| --- | --- | --- | --- |
| training | 27 | 268 | fitted |

The collections of fit mappings of the fit, each one PEtab experiment per simulation of its mappings:

| collection | simulation experiment | kind | PEtab experiments | fit mappings | measurements |
| --- | --- | --- | --- | --- | --- |
| `Coskun2018_training` | `Coskun2018` | training | 10 | 10 | 84 |
| `Feng2023_training` | `Feng2023` | training | 6 | 6 | 40 |
| `Furihata2022_training` | `Furihata2022` | training | 6 | 6 | 39 |
| `Martin2024_training` | `Martin2024` | training | 1 | 3 | 85 |
| `Urva2021_training` | `Urva2021` | training | 1 | 1 | 10 |
| `Urva2022_training` | `Urva2022` | training | 1 | 1 | 10 |

### Data which is not written

The fit excludes the data of 32 fit mappings (kind `excluded`), which the model does not describe; it is no part of the fit and of the problem:

- `Urva2022`: `fm_sc_tir_hepatic_N1`, `fm_sc_tir_hepatic_N2`, `fm_sc_tir_hepatic_N3`, `fm_sc_tir_hepatic_N4`, `fm_sc_tir_hepatic_N5`, `fm_sc_tir_hepatic_N6`, `fm_sc_tir_hepatic_N7`, `fm_sc_tir_hepatic_N8`, `fm_sc_tir_hepatic_N9`, `fm_sc_tir_hepatic_N10`, `fm_sc_tir_hepatic_N11`, `fm_sc_tir_hepatic_N12`, `fm_sc_tir_hepatic_N13`, `fm_sc_tir_hepatic_M1`, `fm_sc_tir_hepatic_M2`, `fm_sc_tir_hepatic_M3`, `fm_sc_tir_hepatic_M4`, `fm_sc_tir_hepatic_M5`, `fm_sc_tir_hepatic_M6`, `fm_sc_tir_hepatic_MO1`, `fm_sc_tir_hepatic_MO2`, `fm_sc_tir_hepatic_MO3`, `fm_sc_tir_hepatic_MO4`, `fm_sc_tir_hepatic_MO5`, `fm_sc_tir_hepatic_MO6`, `fm_sc_tir_hepatic_S1`, `fm_sc_tir_hepatic_S2`, `fm_sc_tir_hepatic_S3`, `fm_sc_tir_hepatic_S4`, `fm_sc_tir_hepatic_S5`, `fm_sc_tir_hepatic_S6`, `fm_sc_tir_hepatic_S7`

The 11 fit mappings of the kind `validation` are the validation data, which the fit does not optimize and evaluates, in the validation problem `../validation`:

- `Coskun2018`: `fm_sc_tir_poc_0p5`, `fm_sc_tir_poc_5`, `fm_sc_tir_poc_10`, `fm_sc_tir_poc_15`
- `Urva2021`: `fm_sc_tir_renal_mild`, `fm_sc_tir_renal_moderate`, `fm_sc_tir_renal_severe`, `fm_sc_tir_renal_end`
- `Urva2022`: `fm_sc_tir_hepatic_mild`, `fm_sc_tir_hepatic_moderate`, `fm_sc_tir_hepatic_severe`

The 1 fit mapping of the kind `outlier` is the outliers, data the fit drops as not usable and evaluates; no problem of the export holds them:

- `Martin2024`: `fm_sc_tir_plasma_tir`

### What PEtab does not express

The gaps of this problem from the catalogue of the differences between a fit of `sbmlsim` and PEtab v2, `sbmlsim.fit.petab_v2.gaps`. Their kind says what they mean for a tool other than `sbmlsim`:

- extension: PEtab has no place for it and the extension `sbmlsim` of `problem.yaml` carries it: `sbmlsim` reads it back exactly, a tool which does not know the extension does not see it.
- lossy: the export transforms it: what another tool reads differs from the fit, and for some of them, as the gap says, also what `sbmlsim` reads back.
- unsupported: PEtab has no representation for it: the fit mappings are left out of the problem, see [Data which is not written](#data-which-is-not-written).

| gap | kind |
| --- | --- |
| [`units`](#units) | extension |
| [`fit-settings`](#fit-settings) | extension |
| [`weights`](#weights) | lossy |
| [`output-times`](#output-times) | lossy |
| [`selections`](#selections) | lossy |

#### units

Kind `extension`: PEtab has no place for it and the extension `sbmlsim` of `problem.yaml` carries it: `sbmlsim` reads it back exactly, a tool which does not know the extension does not see it.

- sbmlsim: pint units on the parameters, the observables and the data
- PEtab v2: -
- what the export does: the data is converted to the units of the model, which is what the objective uses, and the units are written to the extension. A tool which reads the problem without the extension gets the numbers in model units, which is what PEtab assumes anyway

#### fit-settings

Kind `extension`: PEtab has no place for it and the extension `sbmlsim` of `problem.yaml` carries it: `sbmlsim` reads it back exactly, a tool which does not know the extension does not see it.

- sbmlsim: `FitSettings`, i.e. the residual type, the parameter scale the optimizer searches in, the loss function, the weighting of curves and points and the tolerances of the integrator
- PEtab v2: `noiseDistribution` per observable, the objective is the negative log likelihood. The `parameterScale` column of v1 is gone in v2, which says the scale is a property of the optimization and not of the problem
- what the export does: the settings go to the extension, which is required because of them: a tool which reads the problem without the settings optimizes a different objective on the same data. The bounds and the start values are written on the linear scale, i.e. in the units of the model, which is what they are in `sbmlsim` as well

#### weights

Kind `lossy`: the export transforms it: what another tool reads differs from the fit, and for some of them, as the gap says, also what `sbmlsim` reads back.

- sbmlsim: a weight per curve and a weight per point, `ERROR_WEIGHTING` weights a point with `|y/sd|`, i.e. the inverse coefficient of variation, and a count which differs per row weights a point with the count of its row (`count_weighting`)
- PEtab v2: `noiseParameters` per measurement, i.e. the standard deviation
- what the export does: the standard deviation of the data is written as the noise parameter, which is the closest PEtab has. The weights of `sbmlsim` are not a standard deviation, so the objective of a tool which reads the problem differs from the objective of the fit; the weights themselves are in the extension, the count of every measurement of a mapping weighted by the counts of its rows included

#### output-times

Kind `lossy`: the export transforms it: what another tool reads differs from the fit, and for some of them, as the gap says, also what `sbmlsim` reads back.

- sbmlsim: the output of a `Simulation`, i.e. the steps of the integrator, exact `times` or a grid of `steps`
- PEtab v2: the simulation is evaluated at the times of the measurements
- what the export does: the grid goes to the extension so that `sbmlsim` simulates as before; another tool simulates the measurement times, which is the same fit with fewer output points

#### selections

Kind `lossy`: the export transforms it: what another tool reads differs from the fit, and for some of them, as the gap says, also what `sbmlsim` reads back.

- sbmlsim: a fit is a set of `SimulationExperiment` classes, and the selections of a task are the observables of its experiment
- PEtab v2: a problem is one set of tables, the experiment a measurement belongs to is not part of it
- what the export does: the reader builds one simulation experiment for the problem, so a task selects the observables of the whole problem and not those of the experiment it came from

### Measurements at the time of a change

No measurement of the problem is at the time of a change after the start of its simulation, so the fit and PEtab compare every measurement with the same state.

### Reading the problem

`sbmlsim` reads the problem with `from_petab`, which returns the optimization problem and the settings of its fit, and evaluates the cost of the training data at the values the problem starts from:

```python
from pathlib import Path

import numpy as np

from sbmlsim.fit.petab_v2 import from_petab, log_likelihood

problem, settings = from_petab(Path("problem.yaml"))
problem.initialize(settings)
x = np.asarray(problem.x0, dtype=float)
cost = problem.cost_least_square(problem.to_scale(x))
llh = log_likelihood(problem)  # the log-likelihood of PEtab
# the same problem read and evaluated in sbmlsim-core
llh_core = log_likelihood(Path("problem.yaml"))
```

It reads the tables and the extension `sbmlsim`, so the problem it reads is the problem which was written, with the settings, the units and the kind of every fit mapping. The cost is the one `sbmlsim` computes for the fit, up to what the lossy gaps [`weights`](#weights), [`output-times`](#output-times), [`selections`](#selections) say, e.g. the selections of the tasks. A problem which is read comes back as one collection of fit mappings per PEtab experiment.

The extension `sbmlsim` is not required (`required: false` in `problem.yaml`, `required_extension=False` of `to_petab`): a PEtab tool reads the tables, ignores the extension and optimize the objective of PEtab, the negative log-likelihood of the noise model of every observable, which is another fit of the same data. `sbmlsim` reads the extension and uses the objective of the fit.
