"""Public Python model, batch and PEtab calls using the compiled C backend."""

import hashlib
from pathlib import Path

import numpy as np
import pytest
import sbmlsim_core as core
from sbmlsim_core import fitproblem, petab
from test_batch import ROOT, request
from test_fitproblem import _models, _record
from test_petab import files

SBML = (ROOT / "crates/host/tests/decay.xml").read_text()


def test_native_c_execution_and_artifact_identity(tmp_path: Path):
    runtime = core.Runtime(backend="native-c", cache_dir=tmp_path)
    model = runtime.load_sbml(SBML)
    assert runtime.backend == model.backend == "native-c"
    proof = model.native_c_provenance
    assert proof is not None
    library = Path(proof["library_path"])
    assert library.is_relative_to(tmp_path)
    assert hashlib.sha256(library.read_bytes()).hexdigest() == proof["library_sha256"]
    assert runtime.load_sbml(SBML).native_c_provenance == proof
    assert proof["compiler"] and proof["compiler_flags"]

    simulation = request(end=2.0, steps=4)
    native = model.instance().simulate(simulation)
    # the default is the JIT, which computes the bits of the C target
    default = core.Runtime().load_sbml(SBML)
    assert default.backend == "native-jit" and default.native_code == "jit"
    assert default.native_c_provenance is None
    np.testing.assert_array_equal(
        native.values, default.instance().simulate(simulation).values
    )
    np.testing.assert_array_equal(
        model.instance().simulate_prepared(model.prepare(simulation)).values,
        native.values,
    )
    for result in model.simulate_many([simulation, simulation], threads=2):
        assert isinstance(result, core.SimulationOutput)
        np.testing.assert_array_equal(result.values, native.values)
    stepper = model.stepper()
    stepper.advance(2.0)
    assert stepper.values(["y"])[0] == pytest.approx(np.exp(-1), rel=5e-5)


def test_native_c_refusals_do_not_switch_backends(tmp_path: Path, monkeypatch):
    with pytest.raises(ValueError, match="backend"):
        core.Runtime(backend="auto")  # ty: ignore[invalid-argument-type]
    with pytest.raises(ValueError, match="native-jit"):
        core.Runtime(backend="wasmtime-jit")  # ty: ignore[invalid-argument-type]
    runtime = core.Runtime(backend="native-c", timeout_ms=0, cache=False)
    compiled = core.compile_sbml(SBML)
    assert runtime.load_compiled(compiled).backend == "native-c"
    with pytest.raises(core.LoadError, match="load_sbml"):
        runtime.load(compiled.wasm, compiled.description)
    with pytest.raises(core.CompileError):
        runtime.load_sbml("<broken")
    monkeypatch.setenv("CC", str(tmp_path / "missing-compiler"))
    with pytest.raises(core.LoadError, match="compiler"):
        core.Runtime(backend="native-c", cache=False).load_sbml(SBML)
    # the JIT needs no C compiler
    assert core.Runtime(cache=False).load_sbml(SBML).native_code == "jit"


def test_native_c_petab_edits_and_fit(tmp_path: Path):
    data = files()
    problem = petab.Problem.from_files(
        data,
        "problem.yaml",
        runtime=core.Runtime(backend="native-c", cache_dir=tmp_path),
    )
    assert problem.model_provenance
    for provenance in problem.model_provenance.values():
        assert provenance["backend"] == "native-c"
        assert Path(provenance["native_c"]["library_path"]).is_file()
    expected = petab.Problem.from_files(data, "problem.yaml")
    assert problem.llh() == pytest.approx(expected.llh(), rel=1e-8)
    np.testing.assert_allclose(
        problem.evaluate()["simulated"], expected.evaluate()["simulated"], rtol=1e-8
    )
    assert problem.fit({"max_iterations": 100}, threads=2)["x"] == pytest.approx(
        expected.fit({"max_iterations": 100}, threads=2)["x"], rel=1e-5
    )


def test_opt_in_native_c_parameter_jacobian(tmp_path: Path):
    runtime = core.Runtime(backend="native-c", cache_dir=tmp_path)
    simulation = request(end=4, steps=8)
    simulation["sensitivities"] = ["k"]
    models = [
        runtime.load_sbml(SBML, parameter_jacobian=analytic)
        for analytic in (False, True)
    ]
    assert models[0].description.get("jacobian_p") is None
    assert models[1].description["jacobian_p"] is not None
    results = []
    for model in models:
        instance = model.instance()
        result = instance.simulate(simulation)
        assert result.sensitivities is not None
        results.append(result.sensitivities.values)
        stats = instance.stats()
        if model.description.get("jacobian_p") is None:
            assert stats["sensitivity_model_rhs_evals"] > 0
        else:
            assert stats["sensitivity_jac_p_evals"] > 0
            assert stats["sensitivity_model_rhs_evals"] == 0
    # the analytic df/dp takes part in the error test of a step: `dy/dk = -t exp(-k t)` to
    # 2.3e-6 at the relative tolerance 1e-6; the difference quotient keeps the error test of
    # the states alone, which leaves it 3.2e-5 off
    t = np.linspace(0.0, 4.0, 9)
    exact = -t * np.exp(-0.5 * t)
    np.testing.assert_allclose(results[1][:, 1, 0], exact, rtol=1e-5, atol=1e-8)
    np.testing.assert_allclose(results[0], results[1], rtol=1e-4, atol=1e-8)


def test_fit_document_and_augmented_readouts_use_native_c(tmp_path: Path):
    record = _record("toy_decay")
    document = record["problem"]["problem"]
    inputs = _models(record)
    runtime = core.Runtime(backend="native-c", cache_dir=tmp_path)
    built = fitproblem.build(document, inputs, runtime=runtime)
    assert all(
        m.backend == "native-c"
        for m in fitproblem.loaded_models(built["cost"], runtime).values()
    )
    fit = fitproblem.document_problem(document, inputs, runtime=runtime, threads=2)
    ref = fitproblem.document_problem(document, inputs, threads=2)
    for point in record["problem"]["points"]:
        got, failed = fit.residuals(point["x"])
        expected, ref_failed = ref.residuals(point["x"])
        assert failed == ref_failed
        np.testing.assert_allclose(got, expected, rtol=1e-6, atol=1e-8)


def test_native_deadline_interrupts_execution_and_leaves_other_instances_independent():
    # a deadline the long simulation exceeds by far (18 ms of work) and the
    # short one never reaches (13 us), so neither side of the test depends on
    # the load of the machine: with a deadline of one millisecond the short
    # simulation of this test exceeded it on a loaded runner of macOS
    runtime = core.Runtime(timeout_ms=5)
    model = runtime.load_sbml(SBML)
    with pytest.raises(core.InternalError, match="native execution interrupted"):
        model.instance().simulate(request(end=1000, steps=500000))
    short = model.instance().simulate(request(end=1, steps=1))
    assert np.isfinite(short.values).all()
