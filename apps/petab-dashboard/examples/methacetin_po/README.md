# ¹³C-methacetin breath test, oral

The training problem of the pharmacokinetic fit (`PK`) of the model `limax` of [pkdb_models](https://github.com/matthiaskoenig/pkdb_models): the oral 13C-methacetin breath test of the liver function: the O-demethylation of 13C-methacetin by CYP1A2 in the liver and the exhalation of the released 13C-CO2, read out as the recovery rate (`PDR`) and the cumulative recovery (`cPDR`) of the 13C dose in the breath.

| | |
| --- | --- |
| source | `pkdb_models.models.limax`, fit problem `PK`, its training data |
| values | the adopted fit `PK_20261019_090415__53d89` |
| data | 193 measurements of 8 studies: Ciccocioppo2003, Holtmeier2006, KasickaJonderko2008, KasickaJonderko2011, KasickaJonderko2013a, Krumbiegel1985, Lalazar2008, Vranova2013 |
| parameters | 3 estimated |
| reference | log-likelihood 960.2328, the best of 10 starts of the trust region in `sbmlsim_core.petab` |

## What PEtab does not express

The export writes every fit mapping of the training data; it skipped none. Its gaps are `units` (extension), `fit-settings` (extension), `weights` (lossy), `output-times` (lossy), `selections` (lossy), explained in [The export](#the-export) below. The extension `sbmlsim` of `problem.yaml` carries the settings of the fit and is not required (`--portable`), so the dashboard fits the log-likelihood of PEtab and not the weighted least squares of the fit in pkdb_models. 32 of the 193 measurements have no standard deviation in their data; PEtab gives them the noise `1` in the units of the model, so they weigh far less than the measurements with a standard deviation.

The validation data of the fit are a problem of their own, which the example leaves out.

## License

See `LICENSE.md`.

## Regenerating

With pkdb_models at `be28e6933` (pkpdsim 0.64.0, sbmlsim 0.73.0):

```bash
run_petab pkdb_models.models.limax --subset PK --portable -o petab
cp petab/PK/training/problem.yaml petab/PK/training/*.tsv petab/PK/training/*.xml .
```

`run_petab` writes this problem at the values of the adopted fit; the README it writes is the section below.

## The export

The training problem of the fit `PK_20261019_090415__53d89`: its training data, the data the fit optimizes, and its parameters to estimate, as a problem of [PEtab v2](https://petab.readthedocs.io), written by `sbmlsim.fit.petab_v2` of [sbmlsim](https://github.com/matthiaskoenig/sbmlsim) 0.73.0. This file describes the problem, the data it holds and does not hold and what PEtab does not express about the fit; it is no part of the problem.

A fit is written as two problems: the training problem, which a tool fits, and the validation problem, which a tool evaluates at the values of the fit. PEtab v2 has no collection of problems in one YAML file (PEtab v1 had `problems`), so they are two problems with their own files: the validation problem `../validation`.

### The fit problem

|  |  |
| --- | --- |
| fit | `PK_20261019_090415__53d89` |
| problem | training |
| parameter values | the best parameters of the fit `PK_20261019_090415__53d89`, with the values of the adopted fit `CO2_20261017_132011__b60a2` fixed |
| objective | weighted least squares (`least_squares`) |
| residual | `NORMALIZED` |
| loss function | `LINEAR` |
| weighting of the curves | `MAPPING, POINTS` |
| weighting of the points | `ERROR_WEIGHTING` |
| weight of a count per row | `smallest` |
| data at a change | `before` |
| parameter scale | `LOG10` |
| experiments | 12 PEtab experiments of 8 collections of fit mappings |
| observables | 13 of 13 fit mappings |
| measurements | 193 |
| parameters | 3 of the fit, 3 estimated |
| extension `sbmlsim` | not required |

The settings of the fit are `settings` of the extension `sbmlsim`. The parameters of the fit with their bounds and the values the problem starts from, the `nominalValue` of `parameters.tsv`, in the units of the model:

| parameter | target | unit | lower bound | upper bound | value | estimated |
| --- | --- | --- | --- | --- | --- | --- |
| `Ka_dis_metc13` | `Ka_dis_metc13` | 1/hr | 0.5 | 60 | 12.0667 | yes |
| `LI__CYP1A2MET_k` | `LI__CYP1A2MET_k` | 1/min | 0.01 | 10 | 0.698499 | yes |
| `Kp_metc13` | `Kp_metc13` | dimensionless | 0.5 | 3 | 1.90344 | yes |

The fit keeps 7 entities of the model fixed, e.g. at the values of the adopted fits of other fit problems; the condition of the first period of every experiment sets them, in the units of the model:

| entity | value |
| --- | --- |
| `CO2BW` | 3.71947 |
| `BIC12_k` | 0.146992 |
| `BIC21_k` | 0.127137 |
| `BIC13_k` | 0.031259 |
| `BIC31_k` | 0.0260523 |
| `BICFIX_k` | 0.018465 |
| `Ka_dis_co2c13` | 8.30273 |

### Files

| file | content |
| --- | --- |
| `problem.yaml` | the problem: its files and the extension `sbmlsim` |
| `limax_body_flat.xml` | the model `model` (SBML) |
| `conditions.tsv` | the conditions, the changes of the periods of the experiments |
| `experiments.tsv` | the experiments, a period per start and change of a simulation |
| `observables.tsv` | the observables, one per fit mapping, named `<experiment>.<mapping>`, with the noise model |
| `measurements.tsv` | the data of the fit mappings in the units of the model |
| `parameters.tsv` | the parameters with their bounds and nominal values |
| `README.md` | this description |

### Data

The problem has the data of 13 fit mappings with 193 measurements, by what the fit does with them:

| kind | fit mappings | measurements | the fit |
| --- | --- | --- | --- |
| training | 13 | 193 | fitted |

The collections of fit mappings of the fit, each one PEtab experiment per simulation of its mappings:

| collection | simulation experiment | kind | PEtab experiments | fit mappings | measurements |
| --- | --- | --- | --- | --- | --- |
| `Ciccocioppo2003_training` | `Ciccocioppo2003` | training | 1 | 1 | 8 |
| `Holtmeier2006_training` | `Holtmeier2006` | training | 1 | 1 | 6 |
| `KasickaJonderko2008_training` | `KasickaJonderko2008` | training | 2 | 2 | 38 |
| `KasickaJonderko2011_training` | `KasickaJonderko2011` | training | 1 | 1 | 19 |
| `KasickaJonderko2013a_training` | `KasickaJonderko2013a` | training | 4 | 4 | 76 |
| `Krumbiegel1985_training` | `Krumbiegel1985` | training | 1 | 2 | 32 |
| `Lalazar2008_training` | `Lalazar2008` | training | 1 | 1 | 5 |
| `Vranova2013_training` | `Vranova2013` | training | 1 | 1 | 9 |

### Data which is not written

The fit excludes the data of 43 fit mappings (kind `excluded`), which the model does not describe; it is no part of the fit and of the problem:

- `Barstow1990`: `fm_DOB_rest`, `fm_DOB_light_exercise`, `fm_DOB_moderate_exercise`
- `Ciccocioppo2003`: `fm_cPDR_adult`, `fm_cPDR_elderly`
- `Fuller2000`: `fm_DOB`
- `Irving1983`: `fm_DOB_1A`, `fm_DOB_1B`, `fm_DOB_1C`, `fm_DOB_2A`, `fm_DOB_2B`, `fm_DOB_2C`, `fm_DOB_3A`, `fm_DOB_3B`, `fm_DOB_3C`, `fm_DOB_4A`, `fm_DOB_4B`, `fm_DOB_4C`, `fm_DOB_5A`, `fm_DOB_5B`, `fm_DOB_5C`
- `KasickaJonderko2008`: `fm_cPDR_young`, `fm_cPDR_middle_aged`
- `KasickaJonderko2013a`: `fm_cPDR_F_LBMI_FX75`, `fm_cPDR_F_LBMI_BMAD`, `fm_cPDR_M_HBMI_FX75`, `fm_cPDR_M_HBMI_BMAD`
- `Lalazar2008`: `fm_cPDR_control`, `fm_cPDR_hcv`
- `Meineke1993`: `fm_DOB_A`, `fm_DOB_B`, `fm_DOB_C`, `fm_DOB_D`, `fm_DOB_E`
- `Roecker2001`: `fm_DOB_rest`, `fm_DOB_exercise40`, `fm_DOB_exercise75`
- `Vranova2013`: `fm_PDR_cirrhosis`, `fm_cPDR_control`, `fm_cPDR_Child_Pugh_A`, `fm_cPDR_Child_Pugh_B`, `fm_cPDR_Child_Pugh_C`, `fm_cPDR_cirrhosis`

The 11 fit mappings of the kind `validation` are the validation data, which the fit does not optimize and evaluates, in the validation problem `../validation`:

- `Ciccocioppo2003`: `fm_PDR_elderly`
- `Holtmeier2006`: `fm_cPDR_pbc`
- `KasickaJonderko2011`: `fm_PDR_2d`, `fm_PDR_baseline2`, `fm_PDR_18d`
- `Krumbiegel1985`: `fm_cPDR_AC_04`, `fm_cPDR_AC_05`
- `Lalazar2008`: `fm_PDR_hcv`
- `Vranova2013`: `fm_PDR_Child_Pugh_A`, `fm_PDR_Child_Pugh_B`, `fm_PDR_Child_Pugh_C`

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
