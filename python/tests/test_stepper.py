"""Tests of `LoadedModel.stepper` and `Stepper`: a model advanced one interval at a time."""

import json
from concurrent.futures import ThreadPoolExecutor
from functools import cache
from pathlib import Path

import numpy
import pytest
import sbmlsim_core

ROOT = Path(__file__).resolve().parents[2]

# the tolerances of the tests of the stepper of the engine on the cell model
SETTINGS = {"relative_tolerance": 1e-12, "absolute_tolerance": {"scalar": 1e-14}}

# a cell of the tests of the engine: its pattern, protein, position and external substrate
CHANGES = {"pattern": 7.0, "protein_ext": 0.4, "position": 0.3, "[S_ext]": 2.0}

# a parameter of the kinetics of the cell
PARAMETER = "SIM_Km_S"


@cache
def cell() -> sbmlsim_core.LoadedModel:
    """The cell model of the tests of the stepper of the engine, loaded."""
    sbml = (ROOT / "testdata/models/spt_liver_cell.xml").read_text(encoding="utf-8")
    compiled = sbmlsim_core.compile_sbml(sbml)
    return sbmlsim_core.Runtime().load(compiled.wasm, compiled.description)


def selections(model: sbmlsim_core.LoadedModel) -> list[str]:
    """The time and every selection of the model."""
    return ["time", *(s["id"] for s in model.description["selections"])]


def simulate(times: list[float], names: list[str]) -> numpy.ndarray:
    """One simulation of the cell at `times` with the selections `names`."""
    defaults = {
        "maximum_num_steps": 20000,
        "maximum_time_step": 0.0,
        "initial_time_step": 0.0,
        "stiff": True,
        "linear_solver": "auto",
        "jacobian": "auto",
    }
    request = {
        "contract": sbmlsim_core.SIMULATION_CONTRACT,
        "start": times[0],
        "end": times[-1],
        "output": {"times": times},
        "preinit": list(CHANGES.items()),
        "changes": [],
        "selections": names,
        "settings": defaults | SETTINGS,
    }
    return cell().instance().simulate(request).values


def close(a: numpy.ndarray, b: numpy.ndarray) -> bool:
    """Whether `a` is `b` within 3000 times the tolerances of the integration (rtol 1e-12,
    atol 1e-14): the chain of the test is within 914 times of the simulation at the worst,
    the rate PEX."""
    return bool(numpy.all(numpy.abs(a - b) <= 3000 * (1e-12 * numpy.abs(b) + 1e-14)))


def series(stepper: sbmlsim_core.Stepper, dt: float, n: int) -> list[numpy.ndarray]:
    """The states after `n` advances of `dt` from the state and the time of the stepper."""
    return [stepper.advance(stepper.time + dt).state for _ in range(n)]


def test_a_chain_of_advances_is_one_simulation() -> None:
    names = selections(cell())
    times = [float(t) for t in range(0, 241, 4)]
    expected = simulate(times, names)
    stepper = cell().stepper(SETTINGS, CHANGES)
    assert stepper.time == 0.0
    assert close(stepper.values(names), expected[0])
    steps = 0
    for k, t in enumerate(times[1:], start=1):
        advanced = stepper.advance(t)
        steps += advanced.steps
        assert advanced.time == t == stepper.time
        assert numpy.array_equal(advanced.state, stepper.state)
        assert advanced.rejected >= 0
        assert close(stepper.values(names), expected[k]), t
    assert steps > len(times)


def test_the_state_is_described() -> None:
    stepper = cell().stepper(SETTINGS, CHANGES)
    description = cell().description
    assert len(stepper.state_ids) == len(description["states"]) == len(stepper.state)
    # a species which stores its amount is read by its id, one which stores its
    # concentration by `[S]`
    values = stepper.values(stepper.state_ids)
    assert numpy.array_equal(values, stepper.state)
    assert stepper.parameter_ids == [p["id"] for p in description["parameters"]]
    assert len(stepper.parameters) == len(stepper.parameter_ids)
    assert stepper.parameters[stepper.parameter_ids.index("position")] == 0.3
    assert stepper.memory_bytes > 0


def test_an_advance_from_a_given_state() -> None:
    a = cell().stepper(SETTINGS, CHANGES)
    b = cell().stepper(SETTINGS, CHANGES)
    for stepper in (a, b):
        stepper.advance(30.0)
    changed = a.state.copy()
    changed[0] *= 0.5
    a.set_state(changed, 40.0)
    assert numpy.array_equal(a.state, changed)
    assert a.time == 40.0
    a.advance(70.0)
    advanced = b.advance(70.0, state=changed, t0=40.0)
    assert advanced.state.tobytes() == a.state.tobytes()
    # set_state without a time keeps the time
    a.set_state(changed)
    assert a.time == 70.0


def test_set_parameters_by_id() -> None:
    a, b, c = (cell().stepper(SETTINGS, CHANGES) for _ in range(3))
    for stepper in (a, b):
        stepper.set_parameters({PARAMETER: 2.5})
        assert stepper.parameters[stepper.parameter_ids.index(PARAMETER)] == 2.5
    for stepper in (a, b, c):
        stepper.advance(20.0)
    assert a.state.tobytes() == b.state.tobytes()
    assert not numpy.array_equal(a.state, c.state)
    with pytest.raises(sbmlsim_core.RequestError, match="no such parameter"):
        a.set_parameters({"no such parameter": 1.0})
    with pytest.raises(sbmlsim_core.RequestError, match="NaN"):
        a.set_parameters({"position": float("nan")})


def test_rates_of_change_and_elasticities_are_readouts() -> None:
    stepper = cell().stepper(SETTINGS, CHANGES)
    stepper.advance(30.0)
    rates = stepper.values(["S_ext'", "S'", "position'"])
    assert rates[0] < 0 and rates[1] != 0 and rates[2] == 0.0
    elasticity = stepper.values(["uec(SIM, S_ext)"])[0]
    # the independent difference: the concentration set by selection on two copies
    c = stepper.values(["[S_ext]"])[0]
    h = 1e-4 * c

    def rate(value: float) -> float:
        copy = stepper.copy()
        copy.set_values({"[S_ext]": value})
        return float(copy.values(["SIM"])[0])

    expected = (rate(c + h) - rate(c - h)) / (2 * h)
    assert abs(elasticity - expected) <= 1e-6 * abs(expected)
    with pytest.raises(sbmlsim_core.RequestError):
        stepper.values(["no such state'"])
    with pytest.raises(sbmlsim_core.RequestError):
        stepper.values(["uec(SIM, no such species)"])


def test_set_values_by_selection() -> None:
    stepper = cell().stepper(SETTINGS, CHANGES)
    stepper.advance(20.0)
    stepper.set_values({"[S_ext]": 3.0})
    assert stepper.values(["[S_ext]"])[0] == pytest.approx(3.0, rel=1e-15)
    # a compartment keeps the amounts of its species, a concentration after it is one in the
    # new size, one after the other
    amount = stepper.values(["S_ext"])[0]
    stepper.set_values([("Vext", 3.0), ("[P_ext]", 1.0)])
    values = stepper.values(["Vext", "S_ext", "P_ext"])
    assert values[0] == 3.0 and values[1] == amount
    assert values[2] == pytest.approx(3.0, rel=1e-15)
    # a parameter by selection is the one of set_parameters, to the bit
    a, b = stepper.copy(), stepper.copy()
    a.set_values({PARAMETER: 2.5})
    b.set_parameters({PARAMETER: 2.5})
    assert a.advance(40.0).state.tobytes() == b.advance(40.0).state.tobytes()
    state = stepper.state
    for values in ({"protein": 1.0}, {"no such id": 1.0}, {"S": float("nan")}):
        with pytest.raises(sbmlsim_core.RequestError):
            stepper.set_values(values)
    assert stepper.state.tobytes() == state.tobytes()


def test_a_copy_advances_with_the_bits_of_its_source() -> None:
    source = cell().stepper(SETTINGS, CHANGES)
    series(source, 1.0, 10)
    source.set_parameters({"position": 0.6})
    copy = source.copy()
    assert copy.state.tobytes() == source.state.tobytes()
    assert copy.time == source.time
    assert copy.state_ids == source.state_ids
    a, b = series(source, 1.0, 10), series(copy, 1.0, 10)
    assert [x.tobytes() for x in a] == [x.tobytes() for x in b]
    assert copy.parameters.tobytes() == source.parameters.tobytes()


def test_steppers_on_threads_have_the_bits_of_one_thread() -> None:
    def run(k: int) -> list[bytes]:
        stepper = cell().stepper(SETTINGS, {**CHANGES, "[S_ext]": 0.5 * k})
        return [state.tobytes() for state in series(stepper, 2.0, 30)]

    serial = [run(k) for k in range(8)]
    with ThreadPoolExecutor(max_workers=4) as pool:
        threaded = list(pool.map(run, range(8)))
    assert threaded == serial


def test_refusals_leave_the_stepper_usable() -> None:
    stepper = cell().stepper(SETTINGS, CHANGES)
    state = stepper.state
    with pytest.raises(sbmlsim_core.RequestError):
        stepper.advance(1.0, state=state[1:])
    with pytest.raises(sbmlsim_core.RequestError):
        stepper.advance(-1.0)
    with pytest.raises(sbmlsim_core.RequestError):
        stepper.set_state(state, float("inf"))
    with pytest.raises(sbmlsim_core.RequestError, match="no selection"):
        stepper.values(["time", "no such selection"])
    assert stepper.state.tobytes() == state.tobytes()
    stepper.advance(1.0)
    with pytest.raises(sbmlsim_core.RequestError):
        cell().stepper(SETTINGS, {"no such id": 1.0})
    with pytest.raises(ValueError, match="settings"):
        cell().stepper({"no_such_setting": 1.0})


def test_the_default_settings_are_the_ones_of_a_simulation() -> None:
    stepper = cell().stepper()
    advanced = stepper.advance(10.0)
    assert advanced.steps > 0
    assert numpy.all(numpy.isfinite(advanced.state))


def test_the_names_of_the_stepper_are_the_ones_of_javascript() -> None:
    names = json.loads(
        (ROOT / "js/test/fixtures/stepper_names.json").read_text(encoding="utf-8")
    )
    public = {name for name in dir(sbmlsim_core.Stepper) if not name.startswith("_")}
    assert set(names["stepper"]) == public
    assert set(names["loaded_model"]) == {"stepper"}
    assert {
        name for name in dir(sbmlsim_core.AdvanceResult) if not name.startswith("_")
    } == set(names["advance_result"])
