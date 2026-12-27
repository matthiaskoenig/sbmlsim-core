"""Tests of the stochastic simulation of Gillespie, the setting `method` of a request.

Its events and the setting `negative_propensity` are tested with the reversible exchange of
`testdata/models/reversible_dose.xml`, the setting `system_size` with the immigration and
death of `X`.
"""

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


def test_an_event_executes_and_a_negative_net_rate_fires_in_reverse_on_request():
    # X <-> Y with the net rate 0.2 X - 0.4 Y from 50 particles of X, and 50 more of Y at
    # the time 5
    sbml = (ROOT / "testdata/models/reversible_dose.xml").read_text(encoding="utf-8")
    model = sbmlsim_core.Runtime().load_compiled(sbmlsim_core.compile_sbml(sbml))
    instance = model.instance()

    def exchange(**settings: Any) -> dict[str, Any]:
        return request(seed=3, **settings) | {"selections": ["time", "X", "Y"]}

    # the net rate becomes negative, which fails the run by default
    for settings in ({}, {"negative_propensity": "error"}):
        with pytest.raises(
            sbmlsim_core.IntegrationError, match="negative_propensity"
        ) as info:
            instance.simulate(exchange(**settings))
        assert info.value.flag == -1006
    with pytest.raises(ValueError, match="negative_propensity"):
        instance.simulate(exchange(negative_propensity="split"))
    reverse = exchange(negative_propensity="reverse")
    out = instance.simulate(reverse)
    assert out.values.shape == (11, 3)
    time, x, y = out.values.T
    # the particles are kept, and the event of the time 5 adds its 50
    assert np.array_equal(x + y, np.where(time >= 5.0, 100.0, 50.0))
    # the replicates of a batch are the points of the instance
    prepared = model.prepare(reverse)
    with model.batch_executor(threads=2) as executor:
        replicates = executor.simulate_prepared(prepared, [[]] * 4)
    for point, replicate in enumerate(replicates):
        assert isinstance(replicate, sbmlsim_core.SimulationOutput)
        if point == 0:
            assert np.array_equal(replicate.values, out.values)
        single = instance.simulate_prepared(prepared, [], point=point)
        assert np.array_equal(replicate.values, single.values)
        assert np.array_equal(
            replicate.values[:, 1] + replicate.values[:, 2],
            np.where(time >= 5.0, 100.0, 50.0),
        )


def test_the_draws_of_distrib_of_the_event_assignments_are_drawn_at_the_events():
    # the immigration and death of X with two events which draw: a Poisson number of
    # particles, a normal plus a gamma number and a truncated binomial number. The numbers
    # are the ones of `sbmlsim-core simulate` with the seed 3.
    sbml = (ROOT / "testdata/models/event_draws.xml").read_text(encoding="utf-8")
    # the quantiles of the Poisson, gamma and binomial distributions are functions of the
    # math library which the JIT calls; the C of a compiled model does not have them
    with pytest.raises(sbmlsim_core.UnsupportedError, match="math_poisson_ppf"):
        sbmlsim_core.compile_sbml(sbml)
    model = sbmlsim_core.Runtime().load_sbml(sbml)
    assert [event["draws"] for event in model.description["events"]] == [
        ["burst__X__0", "burst__noise__0", "burst__noise__1"],
        ["late__wait__0"],
    ]
    instance = model.instance()

    def drawing(seed: int | None = 3, **settings: Any) -> dict[str, Any]:
        return request(seed=seed, **settings) | {
            "end": 8.0,
            "output": {"uniform": {"steps": 8}},
            "selections": ["time", "X", "noise", "wait"],
        }

    out = instance.simulate(drawing())
    assert out.values[:, 1].tolist() == [0, 3, 7, 14, 23, 62, 64, 72, 67]
    assert out.values[:, 2].tolist() == [0.0] * 5 + [0.4984289068690174] * 4
    assert out.values[:, 3].tolist() == [0, 0, 0, 2, 2, 2, 2, 2, 2]
    # the deterministic simulation draws the same numbers at its events
    deterministic = instance.simulate(drawing(method="deterministic"))
    assert deterministic.values[8, 2] == 0.4984289068690174
    assert deterministic.values[8, 3] == 2.0
    # the points of a prepared batch draw from the child seeds of the seed
    prepared = model.prepare(drawing())
    with model.batch_executor(threads=2) as executor:
        replicates = executor.simulate_prepared(prepared, [[] for _ in range(4)])
    noise = []
    for replicate in replicates:
        assert isinstance(replicate, sbmlsim_core.SimulationOutput)
        noise.append(float(replicate.values[8, 2]))
    assert noise[0] == 0.4984289068690174
    assert len(set(noise)) == 4, noise
    # without a seed the model is refused
    with pytest.raises(
        sbmlsim_core.RequestError, match=r"burst__X__0.*event assignments.*seed"
    ):
        instance.simulate(drawing(seed=None))


def test_a_system_size_keeps_the_mean_and_divides_the_variance(model):
    # with the system size omega the particles omega X follow the Poisson distribution of
    # the mean omega m, m = 100 (1 - exp(-1)) at the time 10: X has the mean m and the
    # variance m / omega
    expected = 100.0 * (1.0 - np.exp(-1.0))
    n = 2000
    with model.batch_executor(threads=2) as executor:
        for omega in (0.5, 4.0, 10.0):
            prepared = model.prepare(request(seed=13, system_size=omega))
            replicates = executor.simulate_prepared(prepared, [[]] * n)
            ends = np.array([replicate.values[-1, 1] for replicate in replicates])
            # whole numbers of particles
            assert np.array_equal(ends, np.round(ends * omega) / omega)
            # five standard errors of the mean and of the variance
            assert abs(ends.mean() - expected) < 5.0 * np.sqrt(expected / omega / n)
            variance = expected / omega
            assert abs(ends.var(ddof=1) - variance) < 5.0 * variance * np.sqrt(2.0 / n)


def test_no_system_size_is_the_system_size_one(model):
    instance = model.instance()
    plain = instance.simulate(request())
    assert np.array_equal(
        instance.simulate(request(system_size=1.0)).values, plain.values
    )
    # the amounts of the system size 4 are quarters, and the firings come four times as fast
    steps = request(system_size=4.0) | {"output": "integrator_steps"}
    x = instance.simulate(steps).values[:, 1]
    assert np.array_equal(np.abs(np.diff(x[:-1])), np.full(len(x) - 2, 0.25))
    assert 400 < len(x) < 700
    # a deterministic simulation ignores a system size
    deterministic = instance.simulate(request(method="deterministic"))
    ignored = instance.simulate(request(method="deterministic", system_size=4.0))
    assert np.array_equal(ignored.values, deterministic.values)


def test_a_system_size_which_is_not_positive_and_finite_is_refused(model):
    instance = model.instance()
    for method in ("gillespie", "deterministic"):
        for omega in (0.0, -1.0, -1e-300, float("inf"), float("nan")):
            with pytest.raises(
                sbmlsim_core.RequestError, match=r"settings\.system_size"
            ):
                instance.simulate(request(method=method, system_size=omega))
        with pytest.raises(ValueError, match="system_size"):
            instance.simulate(request(method=method, system_size="large"))


def test_a_negative_amount_of_a_system_size_fails_in_the_units_of_the_model(model):
    # half a particle of X: the death of the last part of it takes more than there is
    instance = model.instance()
    start = request(system_size=10.0) | {
        "preinit": [["X", 0.25], ["k1", 0.0]],
        "end": 1000.0,
    }
    with pytest.raises(
        sbmlsim_core.IntegrationError,
        match=r"from 0\.05 to -0\.05 \(0\.5 to -0\.5 particles of the system size 10\)",
    ) as info:
        instance.simulate(start)
    assert info.value.flag == -1006
