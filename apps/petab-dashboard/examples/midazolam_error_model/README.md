# Midazolam, estimated error model

A small problem of the pharmacokinetic fit (`PK`) of the model `midazolam` of [pkdb_models](https://github.com/matthiaskoenig/pkdb_models), exported with an estimated error model: the log-likelihood with log-normal noise, whose SD per measurement is `sqrt(SDlog^2 + s^2)`, `SDlog` the known SD of the logarithm of the data and `s` estimated for each group of observables, here midazolam and 1-hydroxymidazolam in plasma.

| | |
| --- | --- |
| source | `pkdb_models.models.midazolam`, fit problem `PK`, the training data of two of its studies |
| values | the adopted fit `PK_20261020_020014__f2901` for the five estimated parameters of the model, which keeps the other six fixed at their values; the start values `0.1` of the noise parameters |
| error model | `ErrorModel(kind="log")` of the likelihood (`objective: likelihood`): `noiseFormula` `(sd ^ 2 + sigma_s__<group> ^ 2) ^ 0.5`, `log-normal`, the SD of the logarithm of each measurement as its `noiseParameters` |
| data | 100 measurements of 2 studies: Mandema1992, Smith1981 |
| parameters | 7 estimated: 5 of the model, `sigma_s__Cveplasma_mid` and `sigma_s__Cveplasma_mid1oh` of the noise |
| reference | log-likelihood 944.7131, the best of 10 starts of the trust region in `sbmlsim-core petab` (and of 40) |

## What PEtab does not express

The export writes every fit mapping of the two studies; it skipped none. The extension `sbmlsim` of `problem.yaml` is not required (`required_extension=False`); it records the error model and the group of every fit mapping (`error_model`, `error_group` of its `observables`) and the group and the role of every noise parameter (`group`, `role` of its `parameters`), which the dashboard shows. The objective of the fit is the log-likelihood of PEtab, so a tool which does not read the extension fits the same objective.

## License

See `LICENSE.md`.

## Regenerating

With pkdb_models at `be28e6933` (pkpdsim 0.64.0) and sbmlsim at `f5f6b43b` (develop after 0.73.0, with `ErrorModel`):

```python
import copy, json
from dataclasses import replace
from pathlib import Path

from sbmlsim.fit import ErrorModel
from sbmlsim.fit.options import ObjectiveType
from sbmlsim.fit.petab_v2.export import to_petab_problems
from pkdb_models.models.midazolam.fitting.fitting import FIT_DEFINITIONS
from pkdb_models.models.midazolam.fitting.mapping_collections import f_collections_pk

STUDIES = ["Mandema1992", "Smith1981"]
ESTIMATED = ["LI__MIDOH_k", "GU__MIDOH_k", "Kp_mid", "LI__MID1OH2GLU_k", "Kp_mid1oh"]
FIT = "PK_20261020_020014__f2901"
adopted = json.loads(
    Path(
        f"pkdb_models/models/midazolam/models/output/fits/{FIT}/parameters.json"
    ).read_text()
)["sets"][0]["values"]

definition = FIT_DEFINITIONS["PK"]
collections = f_collections_pk()
parameters = []
for parameter in definition.parameters:
    if parameter.pid in ESTIMATED:
        parameter = copy.copy(parameter)
        parameter.start_value = adopted[parameter.pid]
        parameters.append(parameter)
settings = replace(
    definition.settings,
    objective=ObjectiveType.LIKELIHOOD,
    error_model=ErrorModel(kind="log"),
)
definition = replace(definition, parameters=parameters, settings=settings)
problem = definition.problem(
    opid="PK",
    mapping_collections=[
        c for s in STUDIES for c in collections[s] if c.kind.value == "training"
    ],
    fixed_values={pid: value for pid, value in adopted.items() if pid not in ESTIMATED},
)
to_petab_problems(
    problem,
    Path("petab"),
    settings=settings,
    required_extension=False,
    origin=f"the adopted fit `{FIT}` of the model parameters, the start values of the noise parameters",
)
```

```bash
cp petab/training/problem.yaml petab/training/*.tsv petab/training/*.xml .
sbmlsim-core petab problem.yaml --fit --starts 10   # the reference
```

The README the export writes is the section below.

## The export

The training problem of the fit `PK`: its training data, the data the fit optimizes, and its parameters to estimate, as a problem of [PEtab v2](https://petab.readthedocs.io), written by `sbmlsim.fit.petab_v2` of [sbmlsim](https://github.com/matthiaskoenig/sbmlsim) 0.73.0. This file describes the problem, the data it holds and does not hold and what PEtab does not express about the fit; it is no part of the problem.

A fit is written as two problems: the training problem, which a tool fits, and the validation problem, which a tool evaluates at the values of the fit. PEtab v2 has no collection of problems in one YAML file (PEtab v1 had `problems`), so they are two problems with their own files; this fit has no validation data, so it has no other problem.

### The fit problem

|  |  |
| --- | --- |
| fit | `PK` |
| problem | training |
| parameter values | the adopted fit `PK_20261020_020014__f2901` of the model parameters, the start values of the noise parameters |
| objective | negative log-likelihood (`likelihood`) |
| residual | `NORMALIZED` |
| loss function | `LINEAR` |
| weighting of the curves | `MAPPING, POINTS` |
| weighting of the points | `ERROR_WEIGHTING` |
| weight of a count per row | `smallest` |
| data at a change | `before` |
| parameter scale | `LOG10` |
| experiments | 5 PEtab experiments of 2 collections of fit mappings |
| observables | 8 of 8 fit mappings |
| measurements | 100 |
| parameters | 7 of the fit, 7 estimated |
| extension `sbmlsim` | not required |

The settings of the fit are `settings` of the extension `sbmlsim`. The parameters of the fit with their bounds and the values the problem starts from, the `nominalValue` of `parameters.tsv`, in the units of the model:

| parameter | target | unit | lower bound | upper bound | value | estimated |
| --- | --- | --- | --- | --- | --- | --- |
| `LI__MIDOH_k` | `LI__MIDOH_k` | 1/min | 0.03 | 20 | 0.956183 | yes |
| `GU__MIDOH_k` | `GU__MIDOH_k` | 1/min | 0.005 | 1 | 0.181364 | yes |
| `Kp_mid` | `Kp_mid` | dimensionless | 0.1 | 10 | 0.977429 | yes |
| `LI__MID1OH2GLU_k` | `LI__MID1OH2GLU_k` | 1/min | 0.03 | 30 | 1.58576 | yes |
| `Kp_mid1oh` | `Kp_mid1oh` | dimensionless | 0.1 | 10 | 0.419391 | yes |
| `sigma_s__Cveplasma_mid` | `sigma_s__Cveplasma_mid` | dimensionless | 0.001 | 10 | 0.1 | yes |
| `sigma_s__Cveplasma_mid1oh` | `sigma_s__Cveplasma_mid1oh` | dimensionless | 0.001 | 10 | 0.1 | yes |

The fit keeps 6 entities of the model fixed, e.g. at the values of the adopted fits of other fit problems; the condition of the first period of every experiment sets them, in the units of the model:

| entity | value |
| --- | --- |
| `GU__Ka_dis_mid` | 2.31913 |
| `Kpdeep_mid` | 0.566396 |
| `kdeep_mid` | 0.0178153 |
| `Kpdeep_mid1oh` | 3.48231 |
| `kdeep_mid1oh` | 0.0144421 |
| `KI__MID1OHGLUEX_f` | 2.6761 |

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

The problem has the data of 8 fit mappings with 100 measurements, by what the fit does with them:

| kind | fit mappings | measurements | the fit |
| --- | --- | --- | --- |
| training | 8 | 100 | fitted |

The collections of fit mappings of the fit, each one PEtab experiment per simulation of its mappings:

| collection | simulation experiment | kind | PEtab experiments | fit mappings | measurements |
| --- | --- | --- | --- | --- | --- |
| `Mandema1992_training` | `Mandema1992` | training | 3 | 5 | 63 |
| `Smith1981_training` | `Smith1981` | training | 2 | 3 | 37 |

### Data which is not written

Every fit mapping of the fit is written: the fit excludes no data and PEtab expresses every mapping.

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
| [`parameter-scale`](#parameter-scale) | extension |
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

#### parameter-scale

Kind `extension`: PEtab has no place for it and the extension `sbmlsim` of `problem.yaml` carries it: `sbmlsim` reads it back exactly, a tool which does not know the extension does not see it.

- sbmlsim: `FitParameter.scale`, the space the optimizer searches one parameter in: the elements of a network are negative and zero, and a parameter which a problem estimates as its logarithm, `log10_k`, has bounds which are not positive; both are searched on the linear scale
- PEtab v2: PEtab v2 has no scale of a parameter. The problems of PEtab SciML carry the column `parameterScale` of PEtab v1
- what the export does: the reader reads the column of a problem of PEtab SciML, the elements of a network are on the linear scale, as is a parameter whose lower bound is not positive, and the scale of a parameter goes to the extension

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
