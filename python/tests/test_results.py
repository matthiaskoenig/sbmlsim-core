"""The starts of a fit drawn from the priors and the store of results (`results/1`).

The store is read and written by Rust, python and JavaScript: `testdata/results` holds a store
written by python (`python.json`) and one written by a page (`javascript.json`, by
`js/test/results.test.mjs`), of the problem `testdata/results/problem`, which every language
reads. `RESULTS_BLESS=1 pytest python/tests/test_results.py` writes `python.json` anew.
"""

from __future__ import annotations

import json
import math
import os
import struct
import warnings
from pathlib import Path
from typing import Any

import numpy as np
import pytest
from sbmlsim_core import petab, results

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "testdata" / "results"
PROBLEM = DATA / "problem" / "problem.yaml"
DEMO = ROOT / "docs" / "demo" / "conversion" / "problem.yaml"

#: The doubles of the opaque entry of the fixtures, every kind of double JSON has no text for.
SPECIALS = [
    math.nan,
    math.inf,
    -math.inf,
    -0.0,
    5e-324,
    1.7976931348623157e308,
    0.1,
]


def bits(value: float) -> int:
    return struct.unpack("<Q", struct.pack("<d", value))[0]


@pytest.fixture(scope="module")
def problem() -> petab.Problem:
    return petab.Problem.from_yaml(str(PROBLEM))


def same(a: Any, b: Any, path: str = "") -> None:
    """Assert that two answers are equal to the bit: their arrays, numbers and the rest."""
    if isinstance(a, np.ndarray):
        assert isinstance(b, np.ndarray), path
        assert a.dtype == b.dtype and a.shape == b.shape, path
        assert a.tobytes() == b.tobytes(), path
    elif isinstance(a, dict):
        assert isinstance(b, dict) and set(a) == set(b), (path, set(a) ^ set(b))
        for key in a:
            same(a[key], b[key], f"{path}.{key}")
    elif isinstance(a, list | tuple):
        assert isinstance(b, list | tuple) and len(a) == len(b), path
        for k, (x, y) in enumerate(zip(a, b, strict=True)):
            same(x, y, f"{path}[{k}]")
    elif isinstance(a, float):
        assert isinstance(b, float) and bits(a) == bits(b), (path, a, b)
    else:
        assert a == b and type(a) is type(b), (path, a, b)


def test_draws_from_the_priors_are_inside_the_bounds_and_follow_the_priors(
    problem: petab.Problem,
) -> None:
    starts = np.array(problem.draw_starts(4000, seed=7, sampling="prior"))
    assert starts.shape == (4000, 2)
    assert np.all((starts >= 0.01) & (starts <= 10.0))
    # k1 of the normal prior (0.5, 0.05), k2 of the log-normal prior (-1.4, 0.5)
    assert abs(starts[:, 0].mean() - 0.5) < 4 * 0.05 / math.sqrt(4000)
    assert abs(starts[:, 0].std() - 0.05) < 0.003
    logs = np.log(starts[:, 1])
    assert abs(logs.mean() + 1.4) < 4 * 0.5 / math.sqrt(4000)
    assert abs(logs.std() - 0.5) < 0.02
    # uniform draws are uniform in the space of the fit, log10 of the positive bounds
    uniform = np.log10(np.array(problem.draw_starts(4000, seed=7)))
    assert (
        abs(uniform.mean() + 0.5) < 0.05 and uniform.min() >= -2 and uniform.max() <= 1
    )


def test_draws_are_a_function_of_the_seed_whose_prefixes_agree(
    problem: petab.Problem,
) -> None:
    a = problem.draw_starts(5, seed=11, sampling="prior")
    assert problem.draw_starts(5, seed=11, sampling="prior") == a
    assert problem.draw_starts(2, seed=11, sampling="prior") == a[:2]
    assert problem.draw_starts(5, seed=12, sampling="prior") != a
    assert problem.draw_starts(0) == []
    with pytest.raises(ValueError, match="is none of"):
        problem.draw_starts(2, sampling="normal")  # ty: ignore[invalid-argument-type]


def test_a_fit_of_starts_from_the_priors_starts_at_the_nominal_values_and_the_draws(
    problem: petab.Problem,
) -> None:
    fit = problem.fit(starts=4, seed=3, sampling="prior", threads=2)
    assert len(fit["runs"]) == 4
    assert fit["runs"][0]["start"] == problem.nominal
    assert [run["start"] for run in fit["runs"][1:]] == problem.draw_starts(
        3, seed=3, sampling="prior"
    )
    assert fit["objective"] == min(run["objective"] for run in fit["runs"])
    assert fit["inner_parameters"] == []
    # the same seed on another number of threads gives the same runs
    again = problem.fit(starts=4, seed=3, sampling="prior", threads=1)
    assert [run["x"] for run in again["runs"]] == [run["x"] for run in fit["runs"]]
    # the chains of a sampling start from draws of the priors as well
    starts = problem.draw_starts(3, seed=4, sampling="prior")
    sample = problem.sample(starts=starts, samples=20, seed=1)
    assert sample["x"].shape == (3, 21, 2)
    # the space of the sampling, log10, and back round the last bit
    np.testing.assert_allclose(sample["values"][:, 0, :], np.array(starts), rtol=1e-15)


def answers(problem: petab.Problem) -> dict[str, Any]:
    """The answers of the fixtures: a fit, a profile, a sampling and an opaque value."""
    fit = problem.fit(starts=3, seed=1, sampling="prior", threads=1)
    profile = problem.profile(fit["x"], settings={"max_points": 6}, threads=1)
    sample = problem.sample(fit["x"], samples=30, seed=2)
    members = [run["x"] for run in fit["runs"]]
    ensemble = problem.predict_ensemble(members, quantiles=[0.1], noise=True, points=12)
    opaque = {
        "specials": np.array(SPECIALS),
        "matrix": np.arange(6.0).reshape(3, 2),
        "label": "a value of no analysis",
        "count": 3,
        "nan": math.nan,
    }
    return {
        "fit": fit,
        "profile": profile,
        "sample": sample,
        "ensemble": ensemble,
        "opaque": opaque,
    }


def test_a_store_reads_back_every_answer_to_the_bit(problem: petab.Problem) -> None:
    written = answers(problem)
    store = results.Results(problem)
    for kind, value in written.items():
        store.add(kind, value, name=f"the {kind}")
    text = store.dumps()
    read = results.loads(text, problem=problem)
    assert read.problem == problem.identity
    for kind, value in written.items():
        same(read.get(kind), value, kind)
        same(read.get(kind, f"the {kind}"), value, kind)
    # a store written again is the same text
    assert read.dumps() == text
    with pytest.raises(KeyError):
        read.get("bands")


def test_a_store_keeps_what_the_no_u_turn_sampler_reports(
    problem: petab.Problem,
) -> None:
    fit = problem.fit(starts=1, seed=1, threads=1)
    sample = problem.sample(
        fit["x"], method="nuts", samples=20, seed=2, nuts={"chains": 2, "tune": 30}
    )
    store = results.Results(problem)
    store.add("sample", sample)
    text = store.dumps()
    read = results.loads(text, problem=problem)
    same(read.get("sample"), sample, "sample")
    reported = read.get("sample")["nuts"]
    assert reported["tuned"] == 30 and len(reported["gradients"]) == 2
    assert reported["step_size"].dtype == np.float64
    assert read.dumps() == text
    # the samples of the chains are the members of an ensemble
    members = petab.ensemble_from_sample(read.get("sample"), burn_in=0)
    assert np.asarray(members).shape == (2 * 21, 2)


def test_a_store_of_the_demo_holds_its_arrays_as_base64() -> None:
    demo = petab.Problem.from_yaml(str(DEMO))
    sample = demo.sample(samples=400, seed=1)
    store = results.Results(demo)
    store.add("sample", sample)
    text = store.dumps()
    # the 2 x 401 x 2 doubles of x and of values, 8 bytes each and a third more of base64
    assert len(text) < 3 * 2 * 401 * 2 * 8 * 4 / 3 + 20000
    document = json.loads(text)
    assert document["entries"][0]["value"]["values"]["shape"] == [1, 401, 2]


def test_a_store_of_another_problem_is_refused_and_of_another_engine_warns(
    problem: petab.Problem, tmp_path: Path
) -> None:
    store = results.Results(problem)
    store.add("fit", problem.fit())
    path = tmp_path / "store.json"
    store.save(path)
    demo = petab.Problem.from_yaml(str(DEMO))
    with pytest.raises(ValueError, match="not of this one"):
        results.load(path, problem=demo)
    # unchecked, it is read
    assert results.load(path, problem=demo, check=False).get("fit")["x"]
    document = json.loads(path.read_text())
    document["problem"]["engine"] = "0.1.0"
    with pytest.warns(results.ResultsWarning, match="engine 0.1.0"):
        results.loads(json.dumps(document), problem=problem)
    document["problem"]["parameters"] = ["k2", "k1"]
    with pytest.raises(ValueError, match="estimates the parameters"):
        results.loads(json.dumps(document), problem=problem)
    for text, message in [
        ("[]", "no object"),
        ("{}", "no contract"),
        ('{"contract": "results/2"}', "is not results/1"),
        ("nope", "no JSON"),
    ]:
        with pytest.raises(ValueError, match=message):
            results.loads(text)
    broken = json.loads(path.read_text())
    broken["entries"][0]["value"]["runs"][0]["x"] = {"f64": "AAAA"}
    with pytest.raises(ValueError, match="no whole doubles"):
        results.loads(json.dumps(broken))


def check_fixture(store: results.Results, problem: petab.Problem) -> None:
    """Check a store of the fixtures against what python computes itself."""
    fit = store.get("fit")
    mine = problem.fit(starts=3, seed=1, sampling="prior", threads=1)
    # the starts are drawn to the bit; the optima agree to the rounding of the engines
    assert [run["start"] for run in fit["runs"]] == [
        run["start"] for run in mine["runs"]
    ]
    for theirs, ours in zip(fit["runs"], mine["runs"], strict=True):
        np.testing.assert_allclose(theirs["x"], ours["x"], rtol=1e-6)
    profile = store.get("profile")
    assert [p["parameter"] for p in profile["profiles"]] == ["k1", "k2"]
    sample = store.get("sample")
    assert sample["x"].shape == (1, 31, 2) and sample["x"].dtype == np.float64
    ensemble = store.get("ensemble")
    assert ensemble["members"] == 3 and ensemble["failures"] == []
    curve = ensemble["curves"][0]
    # the 12 points and the measured times
    times = curve["time"].shape[0]
    assert times >= 12 and curve["prediction"]["quantiles"].shape == (1, times)
    assert curve["observation"]["bands"][1]["level"] == 0.95
    opaque = store.get("opaque")
    assert [bits(v) for v in opaque["specials"]] == [bits(v) for v in SPECIALS]
    np.testing.assert_array_equal(opaque["matrix"], np.arange(6.0).reshape(3, 2))
    assert opaque["label"] == "a value of no analysis" and opaque["count"] == 3
    assert math.isnan(opaque["nan"])
    # read and written again, it reads the same
    again = results.loads(store.dumps())
    for entry in store.entries:
        same(again.get(entry["kind"]), entry["value"], entry["kind"])


def test_the_store_python_writes_is_the_fixture(problem: petab.Problem) -> None:
    path = DATA / "python.json"
    if os.environ.get("RESULTS_BLESS"):
        store = results.Results(problem)
        for kind, value in answers(problem).items():
            store.add(kind, value)
        store.save(path)
    with warnings.catch_warnings():
        # a fixture of an earlier engine is read with a warning
        warnings.simplefilter("ignore", results.ResultsWarning)
        check_fixture(results.load(path, problem=problem), problem)


def test_python_reads_the_store_of_a_page(problem: petab.Problem) -> None:
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", results.ResultsWarning)
        store = results.load(DATA / "javascript.json", problem=problem)
    fit = store.get("fit")
    # a page counts the simulations of a run and the offset of its cost
    assert all(run["simulations"] > 0 for run in fit["runs"])
    check_fixture(store, problem)
