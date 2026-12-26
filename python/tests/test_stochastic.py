"""Tests of the stochastic simulation of Gillespie, the setting `method` of a request."""

from pathlib import Path
from typing import Any

import numpy as np
import pytest
import sbmlsim_core

ROOT = Path(__file__).resolve().parents[2]


def request(seed: int | None = 7, **settings: Any) -> dict[str, Any]:
    """A request of the method of Gillespie for `X` at 11 times over `[0, 10]`.

    `settings` are settings of the integrator, `method` among them.
    """
    return {
        "contract": sbmlsim_core.SIMULATION_CONTRACT,
        "start": 0.0,
        "end": 10.0,
        "output": {"uniform": {"steps": 10}},
        "preinit": [],
        "changes": [],
        "steady_state": None,
        "selections": ["time", "X"],
        "settings": {
            "relative_tolerance": 1e-8,
            "absolute_tolerance": {"scalar": 1e-12},
            "maximum_num_steps": 20000,
            "maximum_time_step": 0.0,
            "initial_time_step": 0.0,
            "stiff": True,
            "linear_solver": "auto",
            "jacobian": "auto",
            "method": "gillespie",
        }
        | settings,
        "seed": seed,
    }


@pytest.fixture(scope="module")
def model() -> sbmlsim_core.LoadedModel:
    """The immigration and death of `X`: `-> X` at the rate 10, `X ->` at 0.1 X, X(0) = 0."""
    sbml = (ROOT / "testdata/models/immigration_death.xml").read_text(encoding="utf-8")
    return sbmlsim_core.Runtime().load_compiled(sbmlsim_core.compile_sbml(sbml))


def test_a_seeded_run_is_reproducible_and_counts_particles(model):
    instance = model.instance()
    out = instance.simulate(request())
    assert out.columns == ["time", "X"]
    assert out.values.shape == (11, 2)
    x = out.values[:, 1]
    assert x[0] == 0.0
    assert np.all(x == np.round(x)) and np.all(x >= 0.0)
    assert np.array_equal(instance.simulate(request()).values, out.values)
    assert np.array_equal(model.instance().simulate(request()).values, out.values)
    assert not np.array_equal(instance.simulate(request(seed=8)).values, out.values)
    # a request without a seed is the one of the default seed of the engine
    unseeded = instance.simulate(request(seed=None)).values
    assert np.array_equal(instance.simulate(request(seed=None)).values, unseeded)


def test_the_deterministic_method_is_the_default(model):
    instance = model.instance()
    named = instance.simulate(request(method="deterministic"))
    default = request()
    del default["settings"]["method"]
    assert np.array_equal(instance.simulate(default).values, named.values)
    assert named.values[10, 1] == pytest.approx(100.0 * (1.0 - np.exp(-1.0)), rel=1e-6)


def test_the_rows_of_a_prepared_batch_are_replicates(model):
    n = 400
    prepared = model.prepare(request())
    assert prepared.n_values == 0
    with model.batch_executor(threads=4) as executor:
        results = executor.simulate_prepared(prepared, [[]] * n)
        again = executor.simulate_prepared(prepared, [[]] * n)
    with model.batch_executor(threads=1) as executor:
        single = executor.simulate_prepared(prepared, [[]] * n)
    ends = np.array([out.values[10, 1] for out in results])
    # the rows do not depend on the threads and the row 0 is the request
    for out, other, one in zip(results, again, single, strict=True):
        assert np.array_equal(out.values, other.values)
        assert np.array_equal(out.values, one.values)
    instance = model.instance()
    assert np.array_equal(results[0].values, instance.simulate(request()).values)
    for point in (0, 1, 2):
        out = instance.simulate_prepared(prepared, point=point)
        assert np.array_equal(out.values, results[point].values)
    assert not np.array_equal(results[1].values, results[0].values)
    assert not np.array_equal(results[2].values, results[0].values)
    assert not np.array_equal(results[2].values, results[1].values)
    assert len({tuple(out.values[:, 1]) for out in results}) > 0.99 * n
    # X(10) follows the Poisson distribution of the mean 100 (1 - exp(-1)) = 63.2
    mean = 100.0 * (1.0 - np.exp(-1.0))
    assert abs(ends.mean() - mean) < 5.0 * np.sqrt(mean / n)
    assert 0.7 * mean < ends.var(ddof=1) < 1.3 * mean


def test_the_limit_of_the_firings_fails_the_run(model):
    instance = model.instance()
    assert instance.simulate(request(maximum_num_firings=100000)).values.shape == (
        11,
        2,
    )
    with pytest.raises(
        sbmlsim_core.IntegrationError, match="maximum_num_firings"
    ) as info:
        instance.simulate(request(maximum_num_firings=5))
    assert info.value.flag == -1006
    prepared = model.prepare(request(maximum_num_firings=5))
    with model.batch_executor(threads=2) as executor:
        errors = executor.simulate_prepared(prepared, [[], []])
    assert [(error.kind, error.flag) for error in errors] == [
        ("integration", -1006)
    ] * 2


def test_requests_the_method_does_not_run_are_refused(model):
    instance = model.instance()
    with pytest.raises(ValueError, match=r"settings\.method"):
        instance.simulate(request(method="tau_leap"))
    with pytest.raises(ValueError, match="maximum_num_firings"):
        instance.simulate(request(maximum_num_firings=-1))
    sensitivities = request() | {"sensitivities": ["k1"]}
    with pytest.raises(sbmlsim_core.UnsupportedError, match="sensitivities"):
        instance.simulate(sensitivities)
