"""The sampling of the posterior of a PEtab problem, the one of `crates/petab/tests/sample.rs`."""

from pathlib import Path

import numpy as np
import pytest
from sbmlsim_core import petab

ROOT = Path(__file__).resolve().parents[2]
DEMO = ROOT / "docs" / "demo" / "conversion"
BOEHM = ROOT / "testdata" / "petab" / "Boehm_JProteomeRes2014"


@pytest.fixture(scope="module")
def problem() -> petab.Problem:
    return petab.Problem.from_yaml(str(DEMO / "problem.yaml"))


def test_a_sampling_gives_arrays_of_the_chains(problem: petab.Problem) -> None:
    x = problem.fit({"max_iterations": 200})["x"]
    answer = problem.sample(
        x, method="parallel_tempering", samples=500, seed=3, proposal={"cov0": 1e-3}
    )
    assert answer["contract"] == "sample/1"
    assert answer["method"] == "parallel_tempering"
    assert answer["parameters"] == problem.parameters
    assert answer["scales"] == ["log10", "log10"]
    assert answer["x"].shape == (4, 501, 2)
    assert answer["values"].shape == (4, 501, 2)
    assert answer["log_posterior"].shape == (4, 501)
    assert answer["betas"][0] == 1.0
    assert answer["swap_rates"].shape == (3,)
    np.testing.assert_allclose(answer["values"], 10.0 ** answer["x"], rtol=1e-15)
    assert np.all(answer["x"] >= answer["lower"]) and np.all(
        answer["x"] <= answer["upper"]
    )
    # the log posterior of a sample is the one of its evaluation
    evaluation = problem.evaluate(list(answer["values"][0, 250]))
    assert answer["log_posterior"][0, 250] == evaluation["unnorm_log_posterior"]
    diagnostics = answer["diagnostics"]
    assert diagnostics["converged"]
    assert diagnostics["ess"].shape == (2,)
    assert np.all(diagnostics["autocorrelation"] > 0)
    # the posterior is around the best fit
    after = answer["x"][0, diagnostics["burn_in"] :]
    np.testing.assert_allclose(after.mean(axis=0), np.log10(x), atol=0.05)
    assert answer["settings"]["tempering"]["chains"] == 4
    assert answer["settings"]["proposal"]["decay_constant"] == 0.51
    assert answer["seconds"] > 0


def test_a_seed_gives_the_same_chains(problem: petab.Problem) -> None:
    a = problem.sample([0.5, 0.3], method="ensemble", samples=100, seed=5)
    b = problem.sample([0.5, 0.3], method="ensemble", samples=100, seed=5)
    np.testing.assert_array_equal(a["x"], b["x"])
    c = problem.sample([0.5, 0.3], method="ensemble", samples=100, seed=6)
    assert not np.array_equal(a["x"], c["x"])
    assert a["x"].shape == (6, 101, 2)


def test_several_starts_are_chains_of_their_own(problem: petab.Problem) -> None:
    answer = problem.sample(
        starts=[[0.5, 0.3], [0.4, 0.35]], samples=50, proposal={"cov0": 1e-3}
    )
    assert answer["x"].shape == (2, 51, 2)
    np.testing.assert_allclose(answer["values"][:, 0], [[0.5, 0.3], [0.4, 0.35]])


def test_the_no_u_turn_sampler_reads_the_gradient_of_the_engine(
    problem: petab.Problem,
) -> None:
    x = problem.fit({"max_iterations": 200})["x"]
    answer = problem.sample(
        x, method="nuts", samples=300, seed=3, nuts={"chains": 2, "tune": 200}
    )
    assert answer["method"] == "nuts"
    assert answer["x"].shape == (2, 301, 2)
    assert answer["values"].shape == (2, 301, 2)
    np.testing.assert_array_equal(answer["betas"], [1.0, 1.0])
    reported = answer["nuts"]
    assert reported["tuned"] == 200
    assert reported["divergences"] == [0, 0]
    assert reported["step_size"].shape == (2,)
    assert sum(reported["gradients"]) + 2 == answer["evaluations"]
    assert answer["settings"]["nuts"] == {
        "chains": 2,
        "tune": 200,
        "max_depth": 8,
        "target_accept": 0.8,
        "mass_matrix": "dense",
    }
    diagnostics = answer["diagnostics"]
    assert np.all(diagnostics["rhat"] < 1.05)
    assert np.all(diagnostics["ess"] > 100)
    np.testing.assert_allclose(
        answer["x"][:, 1:].mean(axis=(0, 1)), np.log10(x), atol=0.05
    )
    # the log posterior of a sample is the one of its evaluation, to the tolerances of the
    # integration with and without the sensitivities
    evaluation = problem.evaluate(list(answer["values"][1, 150]))
    np.testing.assert_allclose(
        answer["log_posterior"][1, 150], evaluation["unnorm_log_posterior"], rtol=1e-6
    )
    # the same chains of a seed, and the members of an ensemble of them
    again = problem.sample(
        x, method="nuts", samples=300, seed=3, nuts={"chains": 2, "tune": 200}
    )
    np.testing.assert_array_equal(again["x"], answer["x"])
    members = petab.ensemble_from_sample(answer, burn_in=1, thin=10)
    assert np.asarray(members).shape == (60, 2)
    # another sampler reports nothing of it
    assert "nuts" not in problem.sample(x, samples=10)
    with pytest.raises(ValueError, match="unknown field"):
        problem.sample(x, method="nuts", nuts={"depth": 4})


def test_a_sampling_refuses_what_it_does_not_know(problem: petab.Problem) -> None:
    with pytest.raises(ValueError, match="is none of"):
        problem.sample(method="gibbs")  # ty: ignore[invalid-argument-type]
    with pytest.raises(ValueError, match="unknown field"):
        problem.sample(proposal={"decay": 0.5})
    with pytest.raises(ValueError, match="no walkers"):
        problem.sample(ensemble={"walkers": 8})
    with pytest.raises(ValueError, match="not at both"):
        problem.sample([0.5, 0.3], starts=[[0.5, 0.3]])
    with pytest.raises(ValueError, match="k1"):
        problem.sample([20.0, 0.3])


def test_a_sampling_of_max_seconds_stops_after_the_starts(
    problem: petab.Problem,
) -> None:
    answer = problem.sample([0.5, 0.3], samples=100, max_seconds=0.0)
    assert answer["stopped"]
    assert answer["iterations"] == 0
    assert answer["x"].shape == (1, 1, 2)


def test_boehm_is_sampled_from_its_best_fit() -> None:
    problem = petab.Problem.from_yaml(str(BOEHM / "problem.yaml"))
    x = problem.fit()["x"]
    answer = problem.sample(x, samples=200, proposal={"cov0": 1e-3})
    assert answer["x"].shape == (1, 201, 9)
    assert np.all(np.isfinite(answer["log_posterior"]))
