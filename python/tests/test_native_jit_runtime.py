"""The native backends of the Python runtime: the JIT (the default), the C target and the
tiered model, which starts on the JIT and takes the library of the C target when it is built.
Every backend computes the same bits."""

from pathlib import Path

import numpy as np
import pytest
import sbmlsim_core as core
from test_batch import ROOT, request

SBML = (ROOT / "crates/host/tests/decay.xml").read_text()

DELAYED = """<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="d"><listOfParameters><parameter id="x" value="1" constant="false"/></listOfParameters>
<listOfRules><rateRule variable="x"><math xmlns="http://www.w3.org/1998/Math/MathML">
<apply><minus/><apply><csymbol encoding="text"
definitionURL="http://www.sbml.org/sbml/symbols/delay">delay</csymbol><ci>x</ci><cn>1</cn>
</apply></apply></math></rateRule></listOfRules></model></sbml>"""


def values(model: core.LoadedModel) -> np.ndarray:
    return model.instance().simulate(request(end=2.0, steps=8)).values


def test_every_backend_computes_the_bits_of_the_c_target(tmp_path: Path):
    c = core.Runtime(backend="native-c", cache_dir=tmp_path).load_sbml(SBML)
    assert c.native_code == "c" and c.native_c_provenance is not None
    jit = core.Runtime().load_sbml(SBML)
    assert jit.backend == "native-jit" and jit.native_code == "jit"
    assert jit.native_fallback is None and jit.native_c_provenance is None
    np.testing.assert_array_equal(values(jit), values(c))

    tiered = core.Runtime(backend="native-tiered", cache_dir=tmp_path).load_sbml(SBML)
    assert tiered.backend == "native-tiered"
    np.testing.assert_array_equal(values(tiered), values(c))
    tiered.wait_for_native_c()
    assert tiered.native_code == "c" and tiered.native_c_provenance is not None
    np.testing.assert_array_equal(values(tiered), values(c))
    # waiting on a model of another backend returns at once
    jit.wait_for_native_c()


def test_a_model_the_jit_does_not_compile_takes_the_c_target():
    model = core.Runtime(cache=False).load_sbml(DELAYED)
    assert model.backend == "native-jit" and model.native_code == "c"
    assert model.native_fallback is not None and "history" in model.native_fallback
    assert np.isfinite(
        model.instance().simulate(request(end=2.0, steps=4)).values
    ).all()


def test_a_tiered_model_without_a_c_compiler_keeps_the_jit(tmp_path: Path, monkeypatch):
    monkeypatch.setenv("CC", str(tmp_path / "missing-compiler"))
    tiered = core.Runtime(backend="native-tiered", cache=False).load_sbml(SBML)
    with pytest.raises(core.LoadError, match="missing-compiler"):
        tiered.wait_for_native_c()
    assert tiered.native_code == "jit"
    assert np.isfinite(values(tiered)).all()


@pytest.mark.parametrize(
    "options",
    [
        {},
        {"optimize": False},
        {"jacobian": "difference_quotient"},
        {"parameter_jacobian": False},
    ],
)
def test_a_compiled_model_loads_with_the_backend_of_the_runtime(
    tmp_path: Path, options: dict
):
    compiled = core.compile_sbml(SBML, **options)
    c = core.Runtime(backend="native-c", cache_dir=tmp_path).load_compiled(compiled)
    assert c.backend == "native-c" and c.native_code == "c"
    jit = core.Runtime().load_compiled(compiled)
    assert jit.backend == "native-jit" and jit.native_code == "jit"
    assert jit.native_fallback is None and jit.native_c_provenance is None
    assert jit.description == c.description == compiled.description
    np.testing.assert_array_equal(values(jit), values(c))
    tiered = core.Runtime(backend="native-tiered", cache_dir=tmp_path).load_compiled(
        compiled
    )
    tiered.wait_for_native_c()
    assert tiered.native_code == "c"
    np.testing.assert_array_equal(values(tiered), values(c))


def test_a_compiled_model_the_jit_does_not_compile_takes_its_c():
    model = core.Runtime(cache=False).load_compiled(core.compile_sbml(DELAYED))
    assert model.backend == "native-jit" and model.native_code == "c"
    assert model.native_fallback is not None and "history" in model.native_fallback
