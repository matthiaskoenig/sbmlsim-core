"""The prediction bands of an ensemble of a PEtab problem, the one of `crates/petab/tests/ensemble.rs`.

The statistics are checked against numpy (`np.quantile`, numpy's weighted `inverted_cdf`,
`np.average`) of the predictions of the members, and the bands of the observation against
the distribution function of the mixture of the normal noise models, from `math.erf`.
"""

import math
from pathlib import Path

import numpy as np
import pytest
from sbmlsim_core import fitplots, petab

_ERF = np.vectorize(math.erf)


def normal_cdf(z: float, mean: np.ndarray, sigma: float) -> np.ndarray:
    """The distribution function of normal distributions at `z`."""
    return 0.5 * (1.0 + _ERF((z - mean) / (sigma * math.sqrt(2.0))))


ROOT = Path(__file__).resolve().parents[2]
DEMO = ROOT / "docs" / "demo" / "conversion"


@pytest.fixture(scope="module")
def problem() -> petab.Problem:
    return petab.Problem.from_yaml(str(DEMO / "problem.yaml"))


@pytest.fixture(scope="module")
def members() -> np.ndarray:
    generator = np.random.default_rng(7)
    return np.array([0.6, 0.25]) * np.exp(0.15 * generator.standard_normal((40, 2)))


def predictions(problem: petab.Problem, members: np.ndarray, points: int) -> np.ndarray:
    """The values of every curve of every member: `(members, curves, times)`."""
    return np.array(
        [
            [curve["values"] for curve in problem.predict(list(x), points=points)]
            for x in members
        ]
    )


def test_the_statistics_are_the_ones_of_numpy(
    problem: petab.Problem, members: np.ndarray
) -> None:
    answer = problem.predict_ensemble(
        members, levels=[0.5, 0.9], quantiles=[0.1, 1.0], points=50
    )
    values = predictions(problem, members, 50)
    assert answer["members"] == 40
    assert answer["failures"] == []
    assert answer["weighted"] is False
    assert answer["parameters"] == problem.parameters
    np.testing.assert_array_equal(answer["levels"], [0.5, 0.9])
    curves = answer["curves"]
    assert [(c["observable"], c["experiment"]) for c in curves] == [
        (c["observable"], c["experiment"])
        for c in problem.predict(list(members[0]), points=50)
    ]
    for k, curve in enumerate(curves):
        y = values[:, k, :]
        p = curve["prediction"]
        assert curve["observation"] is None
        assert p["median"].shape == curve["time"].shape
        np.testing.assert_allclose(p["mean"], y.mean(axis=0), rtol=1e-14)
        np.testing.assert_allclose(p["std"], y.std(axis=0), rtol=1e-9, atol=1e-15)
        np.testing.assert_array_equal(p["median"], np.quantile(y, 0.5, axis=0))
        for band, level in zip(p["bands"], [0.5, 0.9], strict=True):
            assert band["level"] == level
            np.testing.assert_array_equal(
                band["lower"], np.quantile(y, (1 - level) / 2, axis=0)
            )
            np.testing.assert_array_equal(
                band["upper"], np.quantile(y, (1 + level) / 2, axis=0)
            )
        assert p["quantiles"].shape == (2, len(curve["time"]))
        np.testing.assert_array_equal(
            p["quantiles"], np.quantile(y, [0.1, 1.0], axis=0)
        )


def test_weights_are_numpys_weighted_quantiles(
    problem: petab.Problem, members: np.ndarray
) -> None:
    weights = np.arange(40) % 4 * 0.5
    answer = problem.predict_ensemble(
        members, weights=weights, quantiles=[0.0, 0.3], points=30
    )
    assert answer["weighted"] is True
    values = predictions(problem, members, 30)
    for k, curve in enumerate(answer["curves"]):
        y = values[:, k, :]
        p = curve["prediction"]
        mean = np.average(y, axis=0, weights=weights)
        np.testing.assert_allclose(p["mean"], mean, rtol=1e-14)
        std = np.sqrt(np.average((y - mean) ** 2, axis=0, weights=weights))
        np.testing.assert_allclose(p["std"], std, rtol=1e-9, atol=1e-15)

        def weighted(q: float, y: np.ndarray = y) -> np.ndarray:
            return np.array(
                [
                    np.quantile(y[:, t], q, weights=weights, method="inverted_cdf")
                    for t in range(y.shape[1])
                ]
            )

        np.testing.assert_array_equal(p["median"], weighted(0.5))
        np.testing.assert_array_equal(p["bands"][1]["upper"], weighted((1 + 0.95) / 2))
        np.testing.assert_array_equal(p["quantiles"][0], weighted(0.0))
        np.testing.assert_array_equal(p["quantiles"][1], weighted(0.3))


def test_the_observation_is_the_mixture_of_the_noise_models(
    problem: petab.Problem, members: np.ndarray
) -> None:
    weights = 1.0 + np.arange(40) % 3
    answer = problem.predict_ensemble(members, weights=weights, noise=True, points=20)
    values = predictions(problem, members, 20)
    sigma = 0.04  # the noise of the observables of the demo, normal
    for k, curve in enumerate(answer["curves"]):
        assert curve["distribution"] == "normal"
        o = curve["observation"]
        y = values[:, k, :]
        for t in range(len(curve["time"])):

            def cdf(z: float, t: int = t, y: np.ndarray = y) -> float:
                return float(np.average(normal_cdf(z, y[:, t], sigma), weights=weights))

            for q, z in [
                (0.5, o["median"][t]),
                ((1 - 0.68) / 2, o["bands"][0]["lower"][t]),
                ((1 + 0.95) / 2, o["bands"][1]["upper"][t]),
            ]:
                assert abs(cdf(z) - q) < 1e-12
        mean = np.average(y, axis=0, weights=weights)
        np.testing.assert_allclose(o["mean"], mean, rtol=1e-14)
        variance = np.average((y - mean) ** 2, axis=0, weights=weights) + sigma**2
        np.testing.assert_allclose(o["std"], np.sqrt(variance), rtol=1e-12)


def test_the_members_of_a_sample_of_profiles_and_of_runs(
    problem: petab.Problem,
) -> None:
    fit = problem.fit({"max_iterations": 200})
    sample = problem.sample(
        fit["x"],
        method="parallel_tempering",
        samples=200,
        seed=3,
        proposal={"cov0": 1e-3},
    )
    members = petab.ensemble_from_sample(sample, burn_in=20, thin=4)
    np.testing.assert_array_equal(members, sample["values"][0, 20::4])
    burn_in = sample["diagnostics"]["burn_in"]
    assert petab.ensemble_from_sample(sample).shape == (201 - burn_in, 2)
    with pytest.raises(ValueError, match="thinning"):
        petab.ensemble_from_sample(sample, thin=0)

    profiles = problem.profile(fit["x"])
    members = petab.ensemble_from_profiles(profiles)
    assert members.shape[1] == 2 and len(members) > 5
    np.testing.assert_array_equal(members[0], profiles["x"])
    llh = np.array([problem.evaluate(list(m))["llh"] for m in members])
    # the objective of a problem without priors is the negative log-likelihood
    assert np.all(-llh <= profiles["threshold"] + 1e-6)
    assert len(np.unique(members, axis=0)) == len(members)
    lower = profiles["minimum"] + 0.25 * (profiles["threshold"] - profiles["minimum"])
    assert (
        0 < len(petab.ensemble_from_profiles(profiles, threshold=lower)) < len(members)
    )

    runs = [
        {"x": [1.0, 2.0], "objective": 10.5},
        {"x": [3.0, 4.0], "objective": 10.0},
        {"x": [5.0, 6.0], "objective": float("nan")},
        {"x": [7.0, 8.0], "objective": 13.0},
    ]
    np.testing.assert_array_equal(
        petab.ensemble_from_runs(runs, delta=1.0), [[3.0, 4.0], [1.0, 2.0]]
    )
    assert len(petab.ensemble_from_runs(runs)) == 3
    # the runs whose optimizer converged alone, the best of them the best one
    statuses = [
        "RelativeCostTolerance",
        "MaxIterations",
        "PopulationConverged",
        "Failed",
    ]
    told = [
        {**run, "status": status} for run, status in zip(runs, statuses, strict=True)
    ]
    np.testing.assert_array_equal(
        petab.ensemble_from_runs(told, delta=1.0, converged=True), [[1.0, 2.0]]
    )

    bands = problem.predict_ensemble(members, noise=True, points=30)
    spec = fitplots.spec("prediction_bands", {**bands, "measurements": _measurements()})
    assert [plot["title"] for plot in spec["plots"]] == ["obs_a", "obs_b"]
    assert (
        fitplots.prediction_bands({**bands, "measurements": _measurements()})
        is not None
    )


def _measurements() -> list[dict[str, str]]:
    lines = (DEMO / "measurements.tsv").read_text().splitlines()
    header = lines[0].split("\t")
    return [dict(zip(header, line.split("\t"), strict=True)) for line in lines[1:]]


def test_a_failed_member_and_settings_out_of_range(problem: petab.Problem) -> None:
    with pytest.raises(ValueError, match="no members"):
        problem.predict_ensemble([])
    with pytest.raises(ValueError, match="member 0"):
        problem.predict_ensemble([[0.6]])
    with pytest.raises(ValueError, match="level"):
        problem.predict_ensemble([[0.6, 0.25]], levels=[1.0])
    with pytest.raises(ValueError, match="weights"):
        problem.predict_ensemble([[0.6, 0.25]], weights=[1.0, 2.0])
