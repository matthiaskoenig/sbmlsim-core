# /// script
# requires-python = ">=3.14,<3.15"
# dependencies = [
#     "libroadrunner",
# ]
#
# [tool.uv.sources]
# libroadrunner = { index = "roadrunner-dev" }
#
# [[tool.uv.index]]
# name = "roadrunner-dev"
# url = "https://matthiaskoenig.github.io/roadrunner-wheels/simple/"
# explicit = true
# ///
"""The oracle of the stepper: a chain of `oneStep` of roadrunner over a cell model of a tissue.

    uv run scripts/stepper_oracle.py MODEL.xml --out testdata/stepper

or, in an environment which has roadrunner (the one the cell models are simulated in),
`python scripts/stepper_oracle.py MODEL.xml --out testdata/stepper`.

The model is the droplet ischemia-reperfusion model of the liver of the tissue models of
pkdb_models (`pkdb_models/tpm/fat/models/output/droplets_iri_liver.xml`), which the porous media
coupling advances step by step, and the chain is the one of its example
(`pkdb_models/tpm/fat/simulations/iri_droplets_liver.py` with the functions of
`pkdb_models/tpm/common/simulation.py`): the model loaded with the tolerances of the integrator
(`--relative-tolerance`, `--absolute-tolerance`, scalars, which roadrunner scales per state),
reset to the state it was loaded in (`resetToOrigin`) and given the changes of the example with
`setValue` in their order, then advanced in `STEPS` steps of `TEND / STEPS` with
`oneStep(k * dt, dt, reset=(k == 0))`, the integrator reset in the first step only, and the
selections read with `getValue` at the start and after every step.

The selections are the readouts of the example which the engine of sbmlsim-core has (the time,
the simulation time of the rate rule, the concentrations, the rates of the reactions, the volumes
and the parameters); the rates of change of the species (`glc_ext'`) and the unscaled elasticities
(`uec(GLCIM, glc_ext)`) of roadrunner are no selections of the engine and are not recorded
(`not_recorded` of the record).

It writes the model (`<stem>.xml`, the file as it is) and the record (`<stem>_onestep.json`):
the version of roadrunner, the settings of its integrator, the changes, the times of the chain,
the selections and their values, one row per time.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
from pathlib import Path

import roadrunner

# the end of the example and its steps, of 6 min each
TEND = 600.0
STEPS = 100

# the changes of the example, set in their order after `resetToOrigin`: the volumes of a point of
# the porous media of 1 l with a fluid fraction of 0.3, the external and the cellular
# concentrations, the fat state of the calibrated scenario and the temperature of a warm
# simulation
CHANGES: list[tuple[str, float]] = [
    ("Vext", 1.0 * 0.3),
    ("Vli_nofat", 1.0 * 0.7),
    ("[glc_ext]", 5.0),
    ("[lac_ext]", 1.0),
    ("[o2_ext]", 1.2),
    ("[alt_ext]", 0.0),
    ("[ast_ext]", 0.0),
    ("[vldl_ext]", 0.0),
    ("[glc]", 5.0),
    ("[lac]", 1.0),
    ("[o2]", 1.2),
    ("[alt]", 1.0),
    ("[ast]", 0.7),
    ("[pyr]", 0.8),
    ("[atp]", 3.0),
    ("[adp]", 1.0),
    ("[nadh]", 3.9),
    ("[nad]", 0.1),
    ("[ros]", 0.0),
    ("[ffa_ext]", 0.5),
    ("[ffa]", 0.5),
    ("[dg]", 0.8),
    ("[tg]", 0.8),
    ("[ins_ext]", 5e-7),
    ("temperature", 37 + 273.15),
]

# the readouts of the example which are selections of the engine
SELECTIONS: list[str] = [
    "time",
    "tsim",
    # the concentrations
    "[glc_ext]",
    "[o2_ext]",
    "[lac_ext]",
    "[alt_ext]",
    "[ast_ext]",
    "[ffa_ext]",
    "[vldl_ext]",
    "[ins_ext]",
    "[glc]",
    "[o2]",
    "[lac]",
    "[pyr]",
    "[atp]",
    "[adp]",
    "[nadh]",
    "[nad]",
    "[ros]",
    "[alt]",
    "[ast]",
    "[acoa]",
    "[dg]",
    "[ffa]",
    "[tg]",
    "[tg1]",
    "[tg2]",
    "[tg3]",
    "[tg4]",
    "[tgd]",
    # the rates of the reactions
    "GLC2PYR",
    "OXPHOS",
    "ATPU",
    "TGSYN",
    "TGDEG",
    "LDH",
    "TCA",
    "ROSP",
    "ROSD",
    "DGSYN",
    "BOX",
    "DNL",
    # the volumes and the other readouts
    "Vext",
    "Vli",
    "temperature",
    "necrosis",
    "protein_dgat2",
    "protein_ldsyn",
]

# the readouts of the example which are no selections of the engine
NOT_RECORDED: dict[str, str] = {
    "rates of change": "the rate of change of a species (`glc_ext'`) of roadrunner",
    "elasticities": "the unscaled elasticity of a rate (`uec(GLCIM, glc_ext)`) of roadrunner",
}


def chain(path: Path, relative: float, absolute: float) -> dict:
    """The record of the chain of `oneStep` of the model."""
    r = roadrunner.RoadRunner(str(path))
    r.integrator.setValue("absolute_tolerance", absolute)
    r.integrator.setValue("relative_tolerance", relative)
    r.resetToOrigin()
    for key, value in CHANGES:
        r.setValue(key, value)
    dt = TEND / STEPS
    rows = [[r.getValue(key) for key in SELECTIONS]]
    times = [0.0]
    for k in range(STEPS):
        r.oneStep(k * dt, dt, reset=(k == 0))
        times.append((k + 1) * dt)
        rows.append([r.getValue(key) for key in SELECTIONS])
    integrator = r.integrator
    return {
        "roadrunner": roadrunner.__version__,
        "integrator": {
            "name": integrator.getName(),
            "relative_tolerance": integrator.getValue("relative_tolerance"),
            "absolute_tolerance": integrator.getValue("absolute_tolerance"),
            "maximum_num_steps": integrator.getValue("maximum_num_steps"),
            "stiff": integrator.getValue("stiff"),
        },
        "changes": [[key, value] for key, value in CHANGES],
        "tend": TEND,
        "steps": STEPS,
        "reset": "the integrator is reset in the first step only",
        "times": times,
        "selections": SELECTIONS,
        "not_recorded": NOT_RECORDED,
        "values": rows,
    }


def main() -> None:
    """Records the chain of a model into a directory."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("model", type=Path, help="the SBML of the cell model")
    parser.add_argument(
        "--out", type=Path, required=True, help="the directory of the record"
    )
    parser.add_argument("--relative-tolerance", type=float, default=1e-10)
    parser.add_argument("--absolute-tolerance", type=float, default=1e-14)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    stem = args.model.stem
    model = args.out / f"{stem}.xml"
    if model.resolve() != args.model.resolve():
        shutil.copyfile(args.model, model)
    record = {
        "model": model.name,
        "sha256": hashlib.sha256(model.read_bytes()).hexdigest(),
        **chain(model, args.relative_tolerance, args.absolute_tolerance),
    }
    text = json.dumps(record, indent=1) + "\n"
    (args.out / f"{stem}_onestep.json").write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
