"""Batched double-precision dense networks with optional Burn CPU and CUDA support."""

from collections.abc import Sequence
from pathlib import Path
from typing import NamedTuple, Self

import numpy as np
from numpy.typing import ArrayLike, NDArray

from sbmlsim_core import _core

type Array = NDArray[np.float64]


def _backend(name: str = "BurnNetwork"):
    cls = getattr(_core, name, None)
    if cls is None:
        raise ImportError(
            "Build sbmlsim-core with the 'burn' or 'cuda' Cargo feature to use dense networks"
        )
    return cls


def _device(device: str) -> int | None:
    if device == "cpu":
        index = None
    elif device == "cuda":
        index = 0
    elif device.startswith("cuda:") and device[5:].isdecimal():
        index = int(device[5:])
    else:
        raise ValueError("device must be 'cpu', 'cuda' or 'cuda:N'")
    return index


class Vjp(NamedTuple):
    """Outputs, input gradients and weight gradients summed over the batch."""

    outputs: Array
    inputs: Array
    weights: Array


class OdeLoss(NamedTuple):
    """Trajectory mean squared error and its gradients in initial states and weights."""

    loss: float
    initial: Array
    weights: Array


class Network:
    """Evaluate sequential dense layers on 'cpu', 'cuda' or 'cuda:N'.

    Each layer is a pair of output width and activation ('linear', 'relu',
    'tanh' or 'sigmoid'). Concatenate each layer's row-major (output, input)
    matrix followed by its bias vector to form the flat weights.
    """

    def __init__(
        self, input_size: int, layers: Sequence[tuple[int, str]], device: str = "cpu"
    ) -> None:
        """Create a network, for example Network(2, [(4, 'relu'), (1, 'linear')])."""
        index = _device(device)
        self._net = _backend()(input_size, list(layers), index)
        self.input_size = input_size
        self.output_size = layers[-1][0]
        self.weight_count: int = self._net.weight_count
        self.weights: Array | None = None

    @classmethod
    def from_files(
        cls, yaml_path: str | Path, weights_path: str | Path, device: str = "cpu"
    ) -> Self:
        """Load a single-input PEtab SciML network with biased, unshared dense layers."""
        width, layers, weights = _backend().read(
            Path(yaml_path).read_bytes(), Path(weights_path).read_bytes()
        )
        net = cls(width, layers, device)
        net.weights = np.asarray(weights, dtype=np.float64)
        return net

    def _arrays(
        self, inputs: ArrayLike, weights: ArrayLike | None
    ) -> tuple[Array, Array]:
        x = np.asarray(inputs, dtype=np.float64)
        if x.ndim != 2 or x.shape[1] != self.input_size:
            raise ValueError(f"expected input shape (batch, {self.input_size})")
        if weights is None:
            weights = self.weights
        if weights is None:
            raise ValueError("provide weights or load a network with from_files")
        w = np.asarray(weights, dtype=np.float64)
        if w.shape != (self.weight_count,):
            raise ValueError(f"expected a flat vector of {self.weight_count} weights")
        return x.ravel(), w.ravel()

    def forward(self, inputs: ArrayLike, weights: ArrayLike | None = None) -> Array:
        """Compute a matrix of outputs from a (batch, input_size) array."""
        x, w = self._arrays(inputs, weights)
        return self._net.forward(x, w).reshape(-1, self.output_size)

    def vjp(
        self, inputs: ArrayLike, cotangent: ArrayLike, weights: ArrayLike | None = None
    ) -> Vjp:
        """Differentiate the inner product of outputs and a matrix of matching shape."""
        x, w = self._arrays(inputs, weights)
        c = np.asarray(cotangent, dtype=np.float64)
        if c.shape != (x.size // self.input_size, self.output_size):
            raise ValueError(f"expected cotangent shape (batch, {self.output_size})")
        y, dx, dw = self._net.vjp(x, w, c.ravel())
        return Vjp(y.reshape(c.shape), dx.reshape(-1, self.input_size), dw)

    def _ode_arrays(
        self,
        initial: ArrayLike,
        times: ArrayLike,
        weights: ArrayLike | None,
        substeps: int,
    ) -> tuple[Array, Array, Array]:
        x, w = self._arrays(initial, weights)
        t = np.asarray(times, dtype=np.float64)
        if t.ndim != 1:
            raise ValueError("times must be a one-dimensional grid")
        if substeps < 1:
            raise ValueError("substeps must be positive")
        return x, t.ravel(), w

    def integrate(
        self,
        initial: ArrayLike,
        times: ArrayLike,
        weights: ArrayLike | None = None,
        *,
        substeps: int = 1,
    ) -> Array:
        """Solve dx/dt = NN(x) for a batch of initial states with classical RK4.

        All trajectories share a strictly increasing time grid. Each interval
        uses the same number of equal RK4 substeps. Input and output widths
        must agree. Returns (time, batch, state), including the initial batch.
        """
        x, t, w = self._ode_arrays(initial, times, weights, substeps)
        y = self._net.integrate(x, t, w, substeps)
        return y.reshape(t.size, -1, self.input_size)

    def ode_loss_and_grad(
        self,
        initial: ArrayLike,
        times: ArrayLike,
        targets: ArrayLike,
        weights: ArrayLike | None = None,
        *,
        substeps: int = 1,
    ) -> OdeLoss:
        """Differentiate the RK4 trajectory MSE, including the initial sample.

        Targets have shape (time, batch, state). Memory for reverse-mode
        differentiation grows with the total number of integration steps.
        For example, fit an exponential decay rate and offset::

            net = Network(1, [(1, "linear")])
            t = np.linspace(0, 1, 11)
            x = np.array([[1.0], [2.0]])
            targets = np.exp(-t[:, None, None]) * x
            w = np.zeros(2)
            for _ in range(50):
                result = net.ode_loss_and_grad(x, t, targets, w)
                w -= 0.1 * result.weights
        """
        x, t, w = self._ode_arrays(initial, times, weights, substeps)
        y = np.asarray(targets, dtype=np.float64)
        expected = (t.size, x.size // self.input_size, self.input_size)
        if y.shape != expected:
            raise ValueError(f"expected target shape {expected}")
        loss, dx, dw = self._net.ode_loss_and_grad(x, t, y.ravel(), w, substeps)
        return OdeLoss(loss, dx.reshape(-1, self.input_size), dw)


class PetabObjective:
    """Fit objective for a PEtab SciML pre-initialization model.

    One sequential dense network maps scalar parameters to model targets.
    Noise must be numeric and constant. The optimizer works in physical units.
    When any estimated parameter has a prior, this minimizes the negative log
    posterior, including priors on network inputs and each trainable weight.
    Otherwise it minimizes the negative log likelihood. For example, with
    scipy.optimize.minimize::

        obj = PetabObjective("problem.yaml", device="cpu")
        result = minimize(obj.value_and_grad, obj.nominal, jac=True, bounds=obj.bounds)
    """

    def __init__(self, path: str | Path, device: str = "cpu") -> None:
        """Load the PEtab problem and compile its mechanistic model once."""
        self._objective = _backend("BurnObjective")(Path(path), _device(device))
        rows = self._objective.parameters()
        self.parameter_ids: tuple[str, ...] = tuple(row[0] for row in rows)
        self.nominal: Array = np.array([row[1] for row in rows], dtype=np.float64)
        self.has_priors: bool = self._objective.has_priors
        self.bounds: list[tuple[float, float]] = self._objective.bounds()
        self.likelihood_bounds: list[tuple[float, float]] = [
            (row[2], row[3]) for row in rows
        ]

    def value_and_grad(
        self, x: ArrayLike, *, include_priors: bool = True
    ) -> tuple[float, Array]:
        """Return the fit objective and gradient in parameter_ids order.

        By default, bounds intersect the support of each truncated prior.
        The posterior includes uniform priors on bounded parameters without
        an explicit prior and unit density for improper flat priors. Set
        include_priors=False and use likelihood_bounds to fit only the data.
        """
        point = np.asarray(x, dtype=np.float64)
        if point.shape != (len(self.parameter_ids),):
            raise ValueError(
                f"expected a flat vector of {len(self.parameter_ids)} parameters"
            )
        return self._objective.value_and_grad(point.ravel(), include_priors)


def predict(
    yaml: bytes,
    inputs: Sequence[ArrayLike],
    weights: bytes | None = None,
    *,
    dropout_mean: bool = False,
) -> tuple[Array, ...]:
    """Evaluate NN YAML and optional HDF5 weights with the portable Rust kernels.

    Dropout is off by default. For training-reference comparisons, dropout_mean
    replaces each dropout layer with its expected output. This is the mean of
    the complete network only if the subsequent operations are affine.
    """
    return tuple(
        _core.sciml_predict(yaml, list(inputs), weights, dropout_mean=dropout_mean)
    )


def apply_layer(
    kind: str, args: dict, arrays: dict[str, ArrayLike], x: ArrayLike
) -> Array:
    """Apply one PEtab SciML layer using its unqualified parameter names."""
    return _core.sciml_layer(kind, args, arrays, x)


def nominal_parameters(path: str | Path) -> dict[str, dict[str, dict[str, Array]]]:
    """Network, layer and array names mapped to their PEtab initial values."""
    networks: dict[str, dict[str, dict[str, Array]]] = {}
    for key, array in _core.sciml_nominal(path).items():
        _, network, rest = key.split("/", 2)
        layer, name = rest.rsplit("/", 1)
        networks.setdefault(network, {}).setdefault(layer, {})[name] = array
    return networks
