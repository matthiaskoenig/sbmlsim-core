"""The stepper against a chain of `oneStep` of roadrunner over a cell model of a tissue.

The record is `testdata/stepper/droplets_iri_liver_onestep.json` of `scripts/stepper_oracle.py`:
the droplet ischemia-reperfusion model of the liver of the tissue models of pkdb_models,
advanced by roadrunner in 100 steps of 6 min with its readouts between the steps. The stepper
advances the same model over the same steps with the same tolerances and reads the same
selections.

The rule of the agreement: every selection is within 1000 times the tolerances of the
integrator of roadrunner's, `|core - roadrunner| <= 1000 (rtol peak + atol)`, with `peak` the
largest magnitude of the selection over the chain (68 times at the largest, the rate GLC2PYR,
when the record was made). The one selection outside of it is the concentration of the boundary
species `acoa` in the compartment `Vli_nofat`, which the changes resize: roadrunner's `setValue`
of a compartment keeps the amounts of its species, the changes of the engine are the
pre-initialization of PEtab v2, which keeps their concentrations, so the two differ by the ratio
of the sizes over the whole chain.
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

# the factor of the tolerances of the integrator within which the chains agree
FACTOR = 1000.0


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
    return sbmlsim_core.Runtime().load(compiled.wasm, compiled.description)


def stepper(changes: dict[str, float] | None = None) -> sbmlsim_core.Stepper:
    """A stepper of the model with the tolerances and the changes of the record, `changes`
    replacing some of them."""
    integrator = record()["integrator"]
    settings = {
        "relative_tolerance": integrator["relative_tolerance"],
        "absolute_tolerance": {"scalar": integrator["absolute_tolerance"]},
        "maximum_num_steps": integrator["maximum_num_steps"],
    }
    given = dict(record()["changes"]) | (changes or {})
    return model().stepper(settings, given)


def chain(stepper: sbmlsim_core.Stepper) -> numpy.ndarray:
    """The selections of the record at its times, one row per time."""
    names = record()["selections"]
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


def test_the_chain_is_the_one_of_roadrunner() -> None:
    names = record()["selections"]
    expected = numpy.array(record()["values"])
    found = chain(stepper())
    assert found.shape == expected.shape == (record()["steps"] + 1, len(names))
    integrator = record()["integrator"]
    rtol, atol = integrator["relative_tolerance"], integrator["absolute_tolerance"]
    peak = numpy.abs(expected).max(axis=0)
    bound = FACTOR * (rtol * peak + atol)
    for j, name in enumerate(names):
        if name == "[acoa]":
            continue
        worst = numpy.abs(found[:, j] - expected[:, j]).max()
        assert worst <= bound[j], f"{name}: {worst} above {bound[j]}"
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
        assert fnv1a(found) == 0xF13EBB721FFFE8C8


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
