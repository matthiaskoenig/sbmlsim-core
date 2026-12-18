import os
import shutil
from pathlib import Path

import numpy as np
import pytest
from sbmlsim_core import _core, sciml

requires_burn = pytest.mark.skipif(
    not hasattr(_core, "BurnNetwork"), reason="requires the burn Cargo feature"
)


def test_missing_feature(monkeypatch):
    monkeypatch.delattr(_core, "BurnNetwork", raising=False)
    with pytest.raises(ImportError, match="burn"):
        sciml.Network(1, [(1, "linear")])


@requires_burn
def test_forward_and_gradients():
    net = sciml.Network(2, [(1, "tanh")])
    weights = [0.2, 0.3, -0.5]
    x = np.arange(6).reshape(2, 3).T
    expected = np.tanh(x @ np.array(weights[:2]) - 0.5)
    np.testing.assert_allclose(net.forward(x, weights)[:, 0], expected)
    seed = np.array([1.0, 2.0, -3.0])
    v = net.vjp(x, seed[:, None], weights)
    np.testing.assert_allclose(v.outputs[:, 0], expected)
    grad = seed * (1 - expected**2)
    np.testing.assert_allclose(v.inputs, np.outer(grad, weights[:2]))
    np.testing.assert_allclose(v.weights, np.r_[grad @ x, grad.sum()])
    with pytest.raises(ValueError, match="input shape"):
        net.forward(x.T, weights)
    with pytest.raises(ValueError, match="cotangent shape"):
        net.vjp(x, seed, weights)
    with pytest.raises(ValueError, match="weights"):
        net.forward(x, weights[:2])


@requires_burn
def test_load_sequential_network(tmp_path):
    h5py = pytest.importorskip("h5py")
    yaml = tmp_path / "model.yaml"
    yaml.write_text("""nn_model_id: demo
inputs: [{input_id: x}]
layers:
  - layer_id: fc
    layer_type: Linear
    args: {in_features: 2, out_features: 1}
forward:
  - {name: x, op: placeholder, target: x, args: []}
  - {name: a, op: call_module, target: fc, args: [x]}
  - {name: b, op: call_method, target: relu, args: [a]}
  - {name: out, op: output, target: output, args: [b]}
""")
    weights = tmp_path / "weights.h5"
    with h5py.File(weights, "w") as f:
        f["parameters/demo/fc/weight"] = [[1.0, -2.0]]
        f["parameters/demo/fc/bias"] = [0.5]
    net = sciml.Network.from_files(yaml, weights)
    np.testing.assert_equal(net.weights, [1.0, -2.0, 0.5])
    np.testing.assert_equal(net.forward([[1.0, 2.0], [3.0, 1.0]]), [[0.0], [1.5]])


@requires_burn
@pytest.mark.parametrize("case", ["002", "005", "006", "017"])
def test_petab_objective(case):
    suite = os.getenv("SBMLSIM_SCIML_SUITE_PATH")
    if not suite:
        pytest.skip("set SBMLSIM_SCIML_SUITE_PATH to the PEtab SciML test suite")
    root = Path(suite) / "sciml_problem_import" / case
    objective = sciml.PetabObjective(root / "petab/problem.yaml")
    value, grad = objective.value_and_grad(objective.nominal)
    assert value == pytest.approx(-33.306381502948284, abs=1e-3)
    assert len(objective.bounds) == len(grad) == len(objective.parameter_ids)
    for line in (root / "grad_mech.tsv").read_text().splitlines()[1:]:
        name, ref = line.split()
        assert grad[objective.parameter_ids.index(name)] == pytest.approx(
            -float(ref), abs=0.1
        )
    if case == "017":
        assert objective.parameter_ids == ("alpha", "delta", "beta")
        return
    h5py = pytest.importorskip("h5py")
    with h5py.File(root / "grad_net1.hdf5", "r") as f:
        for i, name in enumerate(objective.parameter_ids):
            if name.startswith("net1__"):
                net, layer, kind, indices = name.split("__")
                expected = f[f"parameters/{net}/{layer}/{kind}"][
                    tuple(map(int, indices.split("_")))
                ]
                assert grad[i] == pytest.approx(-expected, abs=0.1)


@requires_burn
def test_reject_dynamic_network():
    suite = os.getenv("SBMLSIM_SCIML_SUITE_PATH")
    if not suite:
        pytest.skip("set SBMLSIM_SCIML_SUITE_PATH to the PEtab SciML test suite")
    with pytest.raises(ValueError, match="pre-initialization"):
        sciml.PetabObjective(
            Path(suite) / "sciml_problem_import/001/petab/problem.yaml"
        )


@requires_burn
def test_train_batched_neural_ode():
    net = sciml.Network(1, [(1, "linear")])
    times = np.linspace(0, 1, 11)
    x = np.array([[1.0], [2.0]])
    targets = np.exp(-times[:, None, None]) * x
    y = net.integrate(x, times, [-1.0, 0.0], substeps=4)
    np.testing.assert_allclose(y, targets, rtol=1e-8)
    w = np.zeros(2)
    result = net.ode_loss_and_grad(x, times, targets, w)
    assert result.initial.shape == x.shape
    expected = 2 * np.sum(x - targets, axis=0) / targets.size
    np.testing.assert_allclose(result.initial, expected)
    loss = result.loss
    for _ in range(10):
        w -= 0.1 * result.weights
        result = net.ode_loss_and_grad(x, times, targets, w)
    assert result.loss < 0.1 * loss
    with pytest.raises(ValueError, match="target shape"):
        net.ode_loss_and_grad(x, times, targets[:, :, 0], w)
    with pytest.raises(ValueError, match="width"):
        sciml.Network(1, [(2, "linear")]).integrate(x, times, [0.0] * 4)


@requires_burn
def test_model_input_and_network_weight_priors(tmp_path):
    suite = os.getenv("SBMLSIM_SCIML_SUITE_PATH")
    if not suite:
        pytest.skip("set SBMLSIM_SCIML_SUITE_PATH to the PEtab SciML test suite")
    source = Path(suite) / "sciml_problem_import/006/petab"
    path = shutil.copytree(source, tmp_path / "petab")
    yaml = path / "problem.yaml"
    base = sciml.PetabObjective(yaml)
    assert not base.has_priors
    table = path / "parameters.tsv"
    lines = table.read_text().splitlines()
    priors = {
        "alpha": "normal\t1;0.5",
        "delta": "uniform\t1;3",
        "net1_input_pre1": "normal\t7;0.01",  # fixed, never contributes
        "net1_input_pre2_est": "normal\t0.3;0.4",
        "net1_ps": "normal\t0;0.6",
    }
    rows = [lines[0] + "\tpriorDistribution\tpriorParameters"]
    rows.extend(line + "\t" + priors.get(line.split()[0], "\t") for line in lines[1:])
    table.write_text("\n".join(rows) + "\n")
    obj = sciml.PetabObjective(yaml)
    assert obj.has_priors
    assert obj.bounds[1] == (1.0, 3.0)
    assert obj.likelihood_bounds == base.bounds
    x = obj.nominal
    pure, dpure = obj.value_and_grad(x, include_priors=False)
    ref, dref = base.value_and_grad(x)
    assert pure == pytest.approx(ref)
    np.testing.assert_allclose(dpure, dref)
    posterior, dpost = obj.value_and_grad(x)
    expected = np.zeros_like(x)
    expected[0] = (x[0] - 1.0) / 0.5**2
    expected[3] = (x[3] - 0.3) / 0.4**2
    expected[4:] = x[4:] / 0.6**2
    np.testing.assert_allclose(dpost - dpure, expected, atol=1e-10)
    assert posterior != pure
    x[1] = 0.99
    with pytest.raises(ValueError, match="delta"):
        obj.value_and_grad(x)
    assert np.isfinite(obj.value_and_grad(x, include_priors=False)[0])
