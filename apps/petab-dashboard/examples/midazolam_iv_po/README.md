# Midazolam, intravenous and oral

The training problem of the pharmacokinetic fit (`PK`) of the model `midazolam` of [pkdb_models](https://github.com/matthiaskoenig/pkdb_models): midazolam, the probe substrate of CYP3A4, intravenous and oral, with its metabolite 1-hydroxymidazolam: the first pass metabolism in the gut wall and the liver, a deep tissue compartment and the glucuronidation of the metabolite.

| | |
| --- | --- |
| source | `pkdb_models.models.midazolam`, fit problem `PK`, its training data |
| values | the adopted fit `PK_20261020_020014__f2901` |
| data | 769 measurements of 27 studies: Allonen1981, Backman1996, Backman1998, Bornemann1985, Chung2006, Darwish2008, Dyk2019, Eap2004, Farkas2007, Greenblatt2003, Greenblatt2004, KawaguchiSuzuki2017, Kharasch2004, Kupferschmidt1995, Lee2002, Link2008, Ma2009, Mandema1992, McCrea1999, Olkkola1993, Olkkola1994, Pentikaeinen1989, Pentikis2007, Shord2010, Smith1981, Tsunoda1999, Yu2004 |
| parameters | 11 estimated |
| reference | log-likelihood 5382.761, the best of 10 starts of the trust region in `sbmlsim_core.petab` |

## What PEtab does not express

The export writes every fit mapping of the training data; it skipped none. Its gaps are `units` (extension), `fit-settings` (extension), `weights` (lossy), `output-times` (lossy), `measurement-at-change` (extension), `selections` (lossy), explained in [The export](#the-export) below. The extension `sbmlsim` of `problem.yaml` carries the settings of the fit and is not required (`--portable`), so the dashboard fits the log-likelihood of PEtab and not the weighted least squares of the fit in pkdb_models. 182 of the 769 measurements have no standard deviation in their data; PEtab gives them the noise `1` in the units of the model, so they weigh far less than the measurements with a standard deviation.

The validation data of the fit are a problem of their own, which the example leaves out.

## License

See `LICENSE.md`.

## Regenerating

With pkdb_models at `be28e6933` (pkpdsim 0.64.0, sbmlsim 0.73.0):

```bash
run_petab pkdb_models.models.midazolam --subset PK --portable -o petab
cp petab/PK/training/problem.yaml petab/PK/training/*.tsv petab/PK/training/*.xml .
```

`run_petab` writes this problem at the values of the adopted fit; the README it writes is the section below.

## The export

The training problem of the fit `PK_20261020_020014__f2901`: its training data, the data the fit optimizes, and its parameters to estimate, as a problem of [PEtab v2](https://petab.readthedocs.io), written by `sbmlsim.fit.petab_v2` of [sbmlsim](https://github.com/matthiaskoenig/sbmlsim) 0.73.0. This file describes the problem, the data it holds and does not hold and what PEtab does not express about the fit; it is no part of the problem.

A fit is written as two problems: the training problem, which a tool fits, and the validation problem, which a tool evaluates at the values of the fit. PEtab v2 has no collection of problems in one YAML file (PEtab v1 had `problems`), so they are two problems with their own files: the validation problem `../validation`.

### The fit problem

|  |  |
| --- | --- |
| fit | `PK_20261020_020014__f2901` |
| problem | training |
| parameter values | the best parameters of the fit `PK_20261020_020014__f2901` |
| objective | weighted least squares (`least_squares`) |
| residual | `NORMALIZED` |
| loss function | `LINEAR` |
| weighting of the curves | `MAPPING, POINTS` |
| weighting of the points | `ERROR_WEIGHTING` |
| weight of a count per row | `smallest` |
| data at a change | `before` |
| parameter scale | `LOG10` |
| experiments | 46 PEtab experiments of 27 collections of fit mappings |
| observables | 67 of 67 fit mappings |
| measurements | 769 |
| parameters | 11 of the fit, 11 estimated |
| extension `sbmlsim` | not required |

The settings of the fit are `settings` of the extension `sbmlsim`. The parameters of the fit with their bounds and the values the problem starts from, the `nominalValue` of `parameters.tsv`, in the units of the model:

| parameter | target | unit | lower bound | upper bound | value | estimated |
| --- | --- | --- | --- | --- | --- | --- |
| `GU__Ka_dis_mid` | `GU__Ka_dis_mid` | 1/hr | 0.3 | 30 | 2.31913 | yes |
| `LI__MIDOH_k` | `LI__MIDOH_k` | 1/min | 0.03 | 20 | 0.956183 | yes |
| `GU__MIDOH_k` | `GU__MIDOH_k` | 1/min | 0.005 | 1 | 0.181364 | yes |
| `Kp_mid` | `Kp_mid` | dimensionless | 0.1 | 10 | 0.977429 | yes |
| `Kpdeep_mid` | `Kpdeep_mid` | dimensionless | 0.01 | 10 | 0.566396 | yes |
| `kdeep_mid` | `kdeep_mid` | 1/min | 0.001 | 1 | 0.0178153 | yes |
| `LI__MID1OH2GLU_k` | `LI__MID1OH2GLU_k` | 1/min | 0.03 | 30 | 1.58576 | yes |
| `Kp_mid1oh` | `Kp_mid1oh` | dimensionless | 0.1 | 10 | 0.419391 | yes |
| `Kpdeep_mid1oh` | `Kpdeep_mid1oh` | dimensionless | 0.01 | 10 | 3.48231 | yes |
| `kdeep_mid1oh` | `kdeep_mid1oh` | 1/min | 0.001 | 1 | 0.0144421 | yes |
| `KI__MID1OHGLUEX_f` | `KI__MID1OHGLUEX_f` | dimensionless | 0.2 | 20 | 2.6761 | yes |

### Files

| file | content |
| --- | --- |
| `problem.yaml` | the problem: its files and the extension `sbmlsim` |
| `midazolam_body_flat.xml` | the model `model` (SBML) |
| `conditions.tsv` | the conditions, the changes of the periods of the experiments |
| `experiments.tsv` | the experiments, a period per start and change of a simulation |
| `observables.tsv` | the observables, one per fit mapping, named `<experiment>.<mapping>`, with the noise model |
| `measurements.tsv` | the data of the fit mappings in the units of the model |
| `parameters.tsv` | the parameters with their bounds and nominal values |
| `README.md` | this description |

### Data

The problem has the data of 67 fit mappings with 769 measurements, by what the fit does with them:

| kind | fit mappings | measurements | the fit |
| --- | --- | --- | --- |
| training | 67 | 769 | fitted |

The collections of fit mappings of the fit, each one PEtab experiment per simulation of its mappings:

| collection | simulation experiment | kind | PEtab experiments | fit mappings | measurements |
| --- | --- | --- | --- | --- | --- |
| `Allonen1981_training` | `Allonen1981` | training | 2 | 2 | 25 |
| `Backman1996_training` | `Backman1996` | training | 1 | 1 | 10 |
| `Backman1998_training` | `Backman1998` | training | 1 | 2 | 20 |
| `Bornemann1985_training` | `Bornemann1985` | training | 2 | 4 | 46 |
| `Chung2006_training` | `Chung2006` | training | 1 | 1 | 7 |
| `Darwish2008_training` | `Darwish2008` | training | 2 | 2 | 28 |
| `Dyk2019_training` | `Dyk2019` | training | 1 | 1 | 8 |
| `Eap2004_training` | `Eap2004` | training | 2 | 4 | 29 |
| `Farkas2007_training` | `Farkas2007` | training | 2 | 2 | 23 |
| `Greenblatt2003_training` | `Greenblatt2003` | training | 1 | 1 | 10 |
| `Greenblatt2004_training` | `Greenblatt2004` | training | 3 | 3 | 61 |
| `KawaguchiSuzuki2017_training` | `KawaguchiSuzuki2017` | training | 1 | 2 | 14 |
| `Kharasch2004_training` | `Kharasch2004` | training | 2 | 3 | 49 |
| `Kupferschmidt1995_training` | `Kupferschmidt1995` | training | 2 | 4 | 41 |
| `Lee2002_training` | `Lee2002` | training | 2 | 2 | 41 |
| `Link2008_training` | `Link2008` | training | 2 | 4 | 52 |
| `Ma2009_training` | `Ma2009` | training | 1 | 2 | 14 |
| `Mandema1992_training` | `Mandema1992` | training | 3 | 5 | 63 |
| `McCrea1999_training` | `McCrea1999` | training | 1 | 4 | 24 |
| `Olkkola1993_training` | `Olkkola1993` | training | 2 | 2 | 23 |
| `Olkkola1994_training` | `Olkkola1994` | training | 1 | 1 | 11 |
| `Pentikaeinen1989_training` | `Pentikaeinen1989` | training | 2 | 2 | 23 |
| `Pentikis2007_training` | `Pentikis2007` | training | 2 | 4 | 56 |
| `Shord2010_training` | `Shord2010` | training | 2 | 2 | 13 |
| `Smith1981_training` | `Smith1981` | training | 2 | 3 | 37 |
| `Tsunoda1999_training` | `Tsunoda1999` | training | 2 | 2 | 23 |
| `Yu2004_training` | `Yu2004` | training | 1 | 2 | 18 |

### Data which is not written

The fit excludes the data of 6 fit mappings (kind `excluded`), which the model does not describe; it is no part of the fit and of the problem:

- `Kharasch1997`: `fm_kharasch1997_mid_iv_inducer`, `fm_kharasch1997_mid1oh_iv_inducer`, `fm_kharasch1997_mid_iv_inhibitor`, `fm_kharasch1997_mid1oh_iv_inhibitor`, `fm_kharasch1997_mid1ohglu_iv_inducer`, `fm_kharasch1997_mid1ohglu_iv_inhibitor`

The 74 fit mappings of the kind `validation` are the validation data, which the fit does not optimize and evaluates, in the validation problem `../validation`:

- `Backman1996`: `fm_mid_po_rifampicin`
- `Backman1998`: `fm_mid_po_rifampicin`, `fm_mid1oh_po_rifampicin`, `fm_mid_po_itraconazole`, `fm_mid1oh_po_itraconazole`
- `Bornemann1985`: `fm_mid_po_30`, `fm_mid1oh_po_30`
- `Chung2006`: `fm_mid_po_rifampicin`, `fm_mid_po_ketoconazole`
- `Dyk2019`: `fm_mid_po_rifampicin`, `fm_mid_po_clarithromycin`
- `Eap2004`: `fm_mid_po_rifampicin`, `fm_mid1oh_po_rifampicin`, `fm_mid_po_low_rifampicin`, `fm_mid1oh_po_low_rifampicin`, `fm_mid_po_low_ketoconazole`, `fm_mid1oh_po_low_ketoconazole`
- `Farkas2007`: `fm_mid_po_grapefruit_juice`
- `Greenblatt2003`: `fm_mid_po_grapefruit_juice`
- `KawaguchiSuzuki2017`: `fm_mid_po_grapefruit_juice`, `fm_mid1oh_po_grapefruit_juice`
- `Kharasch2004`: `fm_mid_iv_rifampicin`, `fm_mid_po_rifampicin`, `fm_mid_iv_troleandomycin`, `fm_mid_po_troleandomycin`, `fm_mid_iv_grapefruit_juice`, `fm_mid_po_grapefruit_juice`
- `Kupferschmidt1995`: `fm_mid_iv_grapefruit_juice`, `fm_mid1oh_iv_grapefruit_juice`, `fm_mid_po_grapefruit_juice`, `fm_mid1oh_po_grapefruit_juice`
- `Lee2002`: `fm_mid_semi_ketoconazole`
- `Link2008`: `fm_mid_iv_rifampicin`, `fm_mid1oh_iv_rifampicin`, `fm_mid_po_rifampicin`, `fm_mid1oh_po_rifampicin`
- `McCrea1999`: `fm_mid1ohtot_urine_1`, `fm_mid1ohtot_urine_2`, `fm_mid_po_ketoconazole_1`, `fm_mid_po_ketoconazole_2`, `fm_mid1oh_po_ketoconazole_1`, `fm_mid1oh_po_ketoconazole_2`, `fm_mid1ohtot_urine_ketoconazole_1`, `fm_mid1ohtot_urine_ketoconazole_2`
- `Olkkola1993`: `fm_mid_iv_erythromycin`, `fm_mid_po_erythromycin`
- `Olkkola1994`: `fm_mid_po_ketoconazole`, `fm_mid_po_itraconazole`
- `Pentikaeinen1989`: `fm_mid_iv_cirrhosis`, `fm_mid_po_cirrhosis`
- `Shord2010`: `fm_mid1ohtot_iv`, `fm_mid1ohtot_po`, `fm_mid_iv_clotrimazole`, `fm_mid1ohtot_iv_clotrimazole`, `fm_mid_po_clotrimazole`, `fm_mid1ohtot_po_clotrimazole`
- `Tsunoda1999`: `fm_mid_iv_ketoconazole`, `fm_mid_po_ketoconazole`
- `Yu2004`: `fm_mid_iv_11`, `fm_mid1ohtot_iv_11`, `fm_mid_iv_13`, `fm_mid1ohtot_iv_13`, `fm_mid_iv_11_itraconazole`, `fm_mid1ohtot_iv_11_itraconazole`, `fm_mid_iv_13_itraconazole`, `fm_mid1ohtot_iv_13_itraconazole`, `fm_mid_iv_33_itraconazole`, `fm_mid1ohtot_iv_33_itraconazole`, `fm_mid_iv_11_rifampicin`, `fm_mid1ohtot_iv_11_rifampicin`, `fm_mid_iv_13_rifampicin`, `fm_mid1ohtot_iv_13_rifampicin`, `fm_mid_iv_33_rifampicin`, `fm_mid1ohtot_iv_33_rifampicin`

The 3 fit mappings of the kind `outlier` are the outliers, data the fit drops as not usable and evaluates; no problem of the export holds them:

- `Kharasch1997`: `fm_kharasch1997_mid_iv`, `fm_kharasch1997_mid1oh_iv`, `fm_kharasch1997_mid1ohglu_iv`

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
| [`measurement-at-change`](#measurement-at-change) | extension |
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

#### measurement-at-change

Kind `extension`: PEtab has no place for it and the extension `sbmlsim` of `problem.yaml` carries it: `sbmlsim` reads it back exactly, a tool which does not know the extension does not see it.

- sbmlsim: a data point at the time of a change after the start is compared with the state before the change (`FitSettings.data_at_change`, `before` by default), e.g. cumulative urine at the end of a collection which a change empties, except the first point of a curve with data at a later time, the start of a collection
- PEtab v2: a measurement at the time of a change of the condition is the value after the change
- what the export does: the setting goes to the extension, so `sbmlsim` compares these measurements as before when it reads the problem, while another tool compares them with the state after the change. The export logs the measurements which take the state before a change; a fit with `data_at_change='after'` or whose data at a change are all first points of their curves has no such gap

#### selections

Kind `lossy`: the export transforms it: what another tool reads differs from the fit, and for some of them, as the gap says, also what `sbmlsim` reads back.

- sbmlsim: a fit is a set of `SimulationExperiment` classes, and the selections of a task are the observables of its experiment
- PEtab v2: a problem is one set of tables, the experiment a measurement belongs to is not part of it
- what the export does: the reader builds one simulation experiment for the problem, so a task selects the observables of the whole problem and not those of the experiment it came from

### Measurements at the time of a change

The fit compares a measurement at the time of a change after the start of its simulation with the state before the change (`data_at_change` `before`, the default of `sbmlsim`), except the first point of a curve, e.g. the cumulative amount in the urine at the end of a collection which the change empties. PEtab compares such a measurement with the state after the change. `sbmlsim` reads the setting from the extension and compares as the fit; a tool which does not read the extension compares the 6 measurements of 6 fit mappings with the state after the change, which differs for every state the change sets (gap [`measurement-at-change`](#measurement-at-change)):

| fit mapping | times |
| --- | --- |
| `Greenblatt2004.fm_mid_iv_1hr` | 60 min |
| `Greenblatt2004.fm_mid_iv_3hr` | 180 min |
| `Lee2002.fm_mid_semi_control1` | 390 min |
| `Lee2002.fm_mid_semi_control2` | 390 min |
| `Pentikis2007.fm_mid_iv` | 30 min |
| `Pentikis2007.fm_mid1ohtot_iv` | 30 min |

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
