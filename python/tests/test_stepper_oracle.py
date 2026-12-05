"""The stepper against a chain of `oneStep` of roadrunner over a cell model of a tissue.

The record is `testdata/stepper/droplets_iri_liver_onestep.json` of `scripts/stepper_oracle.py`:
the droplet ischemia-reperfusion model of the liver of the tissue models of pkdb_models,
advanced by roadrunner in 100 steps of 6 min with its readouts between the steps. The stepper
advances the same model over the same steps with the same tolerances and reads the same
selections.

The rules of the agreement, each three times the worst measured when the record was made,
with `rtol` and `atol` the tolerances of the integrator and `peak` the largest magnitude of a
readout over the chain:

- a selection: `|core - roadrunner| <= 200 (rtol peak + atol)` (68 times at the worst, the
  rate GLC2PYR), and for the selection of a state, row by row,
  `|core - roadrunner| <= 15000 (rtol |roadrunner| + atol_eff)` with `atol_eff` the absolute
  tolerance roadrunner applies to the state (divided by the size of its compartment for a
  concentration), so a selection small against its peak is checked as well (5086 times at the
  worst, the necrosis where it sets in, at 138 min);
- a rate of change `X'`: `|core - roadrunner| <= 2e5 (rtol peak + atol)` (54441 times at the
  worst, `o2_ext'`): a rate is the right hand side, which amplifies the difference of the states
  by the exchange between the fluid and the cell (elasticities up to 1400 l/min);
- an elasticity `uec(R, S)`: against the central difference of roadrunner with a relative step
  of 1e-6 (`elasticities_reference`), `|core - reference| <= 200 (rtol peak + atol) + 4 eps |R| / h`,
  the second term the rounding of the difference quotient of the engine with its step `h` (the
  difference of two values of the rate `R`, which matters where the elasticity is 0 and a
  concentration is near 0: `uec(VLDLS, vldl_ext)` is 1e-10 of noise at 0 mM, where the reference
  is exactly 0); roadrunner's own `uec` is a difference quotient whose step is large where a
  concentration is near 0, 0.8 % off the reference at the hypoxia of the chain.

The one selection outside of the rules is the concentration of the boundary species `acoa` in
the compartment `Vli_nofat`, which the changes resize: roadrunner's `setValue` of a compartment
keeps the amounts of its species, the changes of the engine are the pre-initialization of
PEtab v2, which keeps their concentrations, so the two differ by the ratio of the sizes over the
whole chain.
"""

import json
import platform
from concurrent.futures import ThreadPoolExecutor
from functools import cache
from pathlib import Path
from typing import Any

import numpy
import sbmlsim_core

RECORD = Path(__file__).resolve().parents[2] / "testdata/stepper"

# the relative step of an elasticity of the engine, the cube root of the machine epsilon
ELASTICITY_STEP = 6.055454452393343e-06

# the factors of the tolerances of the integrator within which the chains agree, see the module
FACTOR = 200.0
ROW_FACTOR = 15000.0
RATE_FACTOR = 2e5


@cache
def record() -> dict[str, Any]:
    """The record of roadrunner."""
    text = (RECORD / "droplets_iri_liver_onestep.json").read_text(encoding="utf-8")
    return json.loads(text)


@cache
def model() -> sbmlsim_core.LoadedModel:
    """The model of the record, loaded."""
    sbml = (RECORD / record()["model"]).read_text(encoding="utf-8")
    compiled = sbmlsim_core.compile_sbml(sbml)
    return sbmlsim_core.Runtime().load_compiled(compiled)


def stepper(changes: dict[str, float] | None = None) -> sbmlsim_core.Stepper:
    """A stepper of the model with the tolerances and the changes of the record, `changes`
    replacing some of them."""
    integrator = record()["integrator"]
    # RoadRunner records amount-coordinate species weights, matching the native states of this model.
    states = model().description["states"]
    assert len(states) == 31 and {s["id"] for s in states} == set(
        integrator["absolute_tolerances"]
    )
    assert all(
        not state["kind"]["species"]["stores_concentration"]
        for state in states
        if isinstance(state["kind"], dict)
    )
    settings = {
        "relative_tolerance": integrator["relative_tolerance"],
        "absolute_tolerance": {
            "per_state": [integrator["absolute_tolerances"][s["id"]] for s in states]
        },
        "maximum_num_steps": integrator["maximum_num_steps"],
    }
    given = dict(record()["changes"]) | (changes or {})
    return model().stepper(settings, given)


def chain(
    stepper: sbmlsim_core.Stepper, names: list[str] | None = None
) -> numpy.ndarray:
    """The readouts `names` (the selections of the record without them) at the times of the
    record, one row per time."""
    names = names or record()["selections"]
    rows = [stepper.values(names)]
    for t in record()["times"][1:]:
        stepper.advance(t)
        rows.append(stepper.values(names))
    return numpy.array(rows)


def fnv1a(values: numpy.ndarray) -> int:
    """The FNV-1a hash of the bits of the values, little endian, in C order."""
    state = 0xCBF29CE484222325
    for byte in numpy.ascontiguousarray(values, dtype="<f8").tobytes():
        state = ((state ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return state


def within(found: numpy.ndarray, expected: numpy.ndarray, factor: float) -> None:
    """Every column of `found` is within `factor (rtol peak + atol)` of `expected`."""
    integrator = record()["integrator"]
    rtol, atol = integrator["relative_tolerance"], integrator["absolute_tolerance"]
    bound = factor * (rtol * numpy.abs(expected).max(axis=0) + atol)
    worst = numpy.abs(found - expected).max(axis=0)
    assert numpy.all(worst <= bound), (worst / bound).max()


def test_the_chain_is_the_one_of_roadrunner() -> None:
    names = record()["selections"]
    rates, elasticities = record()["rate_selections"], record()["elasticity_selections"]
    description = model().description
    compartment = {
        state["id"]: state["kind"]["species"]["compartment"]
        for state in description["states"]
        if isinstance(state["kind"], dict)
    }
    sizes = sorted(set(compartment.values()))
    pairs = [name[len("uec(") : -1].split(", ") for name in elasticities]
    of = [rate for rate, _ in pairs] + [f"[{species}]" for _, species in pairs]
    readouts = chain(stepper(), names + rates + elasticities + sizes + of)
    n, m = len(names), len(rates)
    found = readouts[:, :n]
    expected = numpy.array(record()["values"])
    assert found.shape == expected.shape == (record()["steps"] + 1, len(names))
    kept = [j for j, name in enumerate(names) if name != "[acoa]"]
    within(found[:, kept], expected[:, kept], FACTOR)
    within(readouts[:, n : n + m], numpy.array(record()["rates"]), RATE_FACTOR)
    # the elasticities, with the rounding of the difference quotient of the engine
    e, k = len(elasticities), n + m + len(elasticities) + len(sizes)
    found_e = readouts[:, n + m : n + m + e]
    reference = numpy.array(record()["elasticities_reference"])
    integrator = record()["integrator"]
    rtol, atol = integrator["relative_tolerance"], integrator["absolute_tolerance"]
    sized = dict(zip(sizes, readouts[:, n + m + e : k].T, strict=True))
    for j, (_, species) in enumerate(pairs):
        rate, c = readouts[:, k + j], readouts[:, k + e + j]
        h = ELASTICITY_STEP * numpy.maximum(
            numpy.abs(c),
            integrator["absolute_tolerances"][species]
            / sized[compartment[species]]
            / rtol,
        )
        rounding = 4 * numpy.finfo(float).eps * numpy.abs(rate) / h
        peak = numpy.abs(reference[:, j]).max()
        bound = FACTOR * (rtol * peak + atol) + rounding
        assert numpy.all(numpy.abs(found_e[:, j] - reference[:, j]) <= bound), species
    # the selections of states row by row, with the absolute tolerance roadrunner applies
    integrator = record()["integrator"]
    rtol, tolerances = (
        integrator["relative_tolerance"],
        integrator["absolute_tolerances"],
    )
    size = sized
    for j, name in enumerate(names):
        state = name.strip("[]")
        if name == "[acoa]" or state not in tolerances:
            continue
        atol = tolerances[state]
        if name.startswith("["):
            atol = atol / size[compartment[state]]
        bound = ROW_FACTOR * (rtol * numpy.abs(expected[:, j]) + atol)
        assert numpy.all(numpy.abs(found[:, j] - expected[:, j]) <= bound), name
    # the necrosis of the ischemia reaches the whole cell within the chain
    assert found[-1, names.index("necrosis")] > 0.99
    # the concentration of acoa: kept by the engine, its amount kept by roadrunner
    acoa = names.index("[acoa]")
    resized = dict(record()["changes"])["Vli_nofat"]
    assert numpy.allclose(found[:, acoa], 0.1, rtol=1e-12)
    assert numpy.allclose(expected[:, acoa], 0.1 * 1.5 / resized, rtol=1e-12)
    # the bits of the native engine where the C library is glibc on x86_64, whose `pow` the
    # step size control of CVODE takes; the chain of engine.wasm (`js/test/stepper.test.mjs`)
    # agrees with it within the tolerances of the integrator, not to the bit
    if (platform.system(), platform.machine(), platform.libc_ver()[0]) == (
        "Linux",
        "x86_64",
        "glibc",
    ):
        assert fnv1a(found) == 0x5AFE8EEBA00F3FCE


def test_steppers_of_the_model_on_threads_have_the_bits_of_one_thread() -> None:
    def run(k: int) -> bytes:
        return chain(stepper({"temperature": 273.15 + 4.0 + 8.0 * k})).tobytes()

    serial = [run(k) for k in range(4)]
    with ThreadPoolExecutor(max_workers=4) as pool:
        threaded = list(pool.map(run, range(4)))
    assert threaded == serial


def test_copies_of_a_stepper_on_threads_have_the_bits_of_the_source() -> None:
    names = record()["selections"]
    source = stepper()
    times = record()["times"]
    for t in times[1:21]:
        source.advance(t)
    copies = [source.copy() for _ in range(4)]

    def run(s: sbmlsim_core.Stepper) -> bytes:
        rows = [s.values(names)]
        for t in times[21:]:
            s.advance(t)
            rows.append(s.values(names))
        return numpy.array(rows).tobytes()

    with ThreadPoolExecutor(max_workers=4) as pool:
        threaded = list(pool.map(run, copies))
    assert threaded == [run(source)] * 4
