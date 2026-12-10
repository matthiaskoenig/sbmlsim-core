"""The estimated noise parameters of a document `fitproblem/1.1` (sbmlsim's error models).

A noise parameter with `estimate: true` is a parameter of the fit, once however many mappings
name it, after the parameters of the document: the log-likelihood of the document is the one of
the PEtab problem of the same data, whose noise parameter is an estimated parameter of its
parameter table, and a fit, its analyses and a predictive check read it as any parameter.
"""

from __future__ import annotations

import copy
import json
import math
import random
from pathlib import Path
from typing import Any

import pytest
from sbmlsim_core import fitproblem, petab

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "testdata" / "fit"
RECORD = json.loads((FIXTURES / "toy_decay.json").read_text(encoding="utf-8"))
MODEL = (FIXTURES / "models" / RECORD["models"]["model"]["file"]).read_text("utf-8")
MODELS = {"model": MODEL}

#: the rate of the decay and the noise of the logarithm of the data no SD covers
RATE, SIGMA = 0.2, 0.25
TIMES = [float(t) for t in range(1, 11)]
#: the SD of the logarithm of the rows of the three curves
SD_LOG = [0.0, 0.05, 0.1]
_draws = random.Random(391)
#: standard normal draws, ten per curve
Z = [[_draws.gauss(0.0, 1.0) for _ in TIMES] for _ in SD_LOG]


def _data(curve: int) -> list[float]:
    sigma = math.sqrt(SD_LOG[curve] ** 2 + SIGMA**2)
    return [
        math.exp(-RATE * t + sigma * z) for t, z in zip(TIMES, Z[curve], strict=True)
    ]


def _document() -> dict[str, Any]:
    """The toy decay with three curves of synthetic data which share the noise `sigma_s`."""
    document = copy.deepcopy(RECORD["problem"]["problem"])
    document["contract"] = fitproblem.FITPROBLEM_CONTRACT
    document["settings"]["objective"] = "likelihood"
    document["settings"]["relative_tolerance"] = 1e-10
    scan = document["groups"][0]["scan"]
    scan["settings"]["relative_tolerance"] = 1e-10
    scan["settings"]["absolute_tolerance"] = {"per_state": [1e-12]}
    template = document["mappings"][0]
    mappings = []
    for curve, sd_log in enumerate(SD_LOG):
        mapping = copy.deepcopy(template)
        key = f"fm_decay_{curve}"
        mapping["id"] = f"ToyDecay.{key}"
        mapping["mapping"] = key
        mapping["data"]["x"] = TIMES
        mapping["data"]["y"] = _data(curve)
        mapping["weights"]["points"] = [1.0] * len(TIMES)
        mapping["noise"] = {
            "declared": True,
            "formula": "sqrt(sd^2 + sigma_s^2)",
            "distribution": "log-normal",
            "observable": None,
            "placeholders": ["sd"],
            "placeholder_values": [[sd_log] for _ in TIMES],
            "parameters": [
                {
                    "id": "sigma_s",
                    "value": 1.0,
                    "estimate": True,
                    "lower": 1e-3,
                    "upper": 10.0,
                }
            ],
            "selections": [],
        }
        mappings.append(mapping)
    document["mappings"] = mappings
    document["groups"][0]["mappings"] = [0, 1, 2]
    return document


def _petab_files() -> dict[str, bytes]:
    """The PEtab v2 problem of the same data: one observable per curve, the SD of the logarithm
    of every row its noise parameter and `sigma_s` an estimated parameter."""
    observables = "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution\t"
    observables += "noisePlaceholders\n"
    measurements = "observableId\ttime\tmeasurement\tnoiseParameters\n"
    for curve, sd_log in enumerate(SD_LOG):
        observable = f"obs_{curve}"
        observables += f"{observable}\tA\tsqrt(sd_{observable}^2 + sigma_s^2)\tlog-normal\tsd_{observable}\n"
        for t, y in zip(TIMES, _data(curve), strict=True):
            measurements += f"{observable}\t{t!r}\t{y!r}\t{sd_log!r}\n"
    return {
        "problem.yaml": (
            b"format_version: 2.0.0\n"
            b"parameter_files: [parameters.tsv]\n"
            b"model_files:\n  toy: {location: model.xml, language: sbml}\n"
            b"observable_files: [observables.tsv]\n"
            b"measurement_files: [measurements.tsv]\n"
        ),
        "model.xml": MODEL.encode(),
        "observables.tsv": observables.encode(),
        "measurements.tsv": measurements.encode(),
        "parameters.tsv": (
            b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate\n"
            b"k\t0.01\t1\t0.2\ttrue\n"
            b"sigma_s\t0.001\t10\t1\ttrue\n"
        ),
    }


def test_a_noise_parameter_three_mappings_share_is_one_parameter_of_the_problem() -> (
    None
):
    problem = fitproblem.document_problem(_document(), MODELS, threads=2)
    assert problem.parameters == ["k", "sigma_s"]


def test_the_log_likelihood_is_the_one_of_the_petab_problem_of_the_same_data() -> None:
    problem = fitproblem.document_problem(_document(), MODELS, threads=2)
    reference = petab.Problem.from_files(
        _petab_files(),
        "problem.yaml",
        relative_tolerance=1e-10,
        absolute_tolerance=1e-12,
    )
    assert sorted(reference.parameters) == ["k", "sigma_s"]
    for rate, sigma in [(0.2, 0.25), (0.3, 0.1), (0.15, 0.6), (0.25, 1.0)]:
        values = {"k": rate, "sigma_s": sigma}
        llh = reference.llh([values[p] for p in reference.parameters])
        cost = problem.cost([math.log10(rate), math.log10(sigma)])
        assert -cost == pytest.approx(llh, rel=1e-9, abs=1e-9), values


def test_a_fit_estimates_the_noise_parameter_and_analyses_it() -> None:
    answer = fitproblem.fit(
        _document(),
        MODELS,
        seed=7,
        size=3,
        identifiability={"fisher": {}, "profile": {"pids": ["sigma_s"]}},
    )
    fitted = {p["id"]: p["value"] for p in answer["parameters"]}
    assert list(fitted) == ["k", "sigma_s"]
    assert fitted["k"] == pytest.approx(RATE, abs=0.02)
    assert fitted["sigma_s"] == pytest.approx(SIGMA, rel=0.25)
    analysed = answer["identifiability"]
    assert analysed["fisher"]["pids"] == ["k", "sigma_s"]
    profile = analysed["profile"]["profiles"]["sigma_s"]
    assert profile["ci_lower"] < SIGMA < profile["ci_upper"]


def test_a_predictive_check_takes_the_value_of_the_noise_parameter() -> None:
    check = fitproblem.predictive_check(
        _document(),
        MODELS,
        [[RATE, SIGMA]],
        {"factors": {"k": {"type": "LogNormal", "median": None, "cv": 0.3}}},
        n_subjects=8,
        seed=7,
    )
    assert check["n_subjects"] == 8
