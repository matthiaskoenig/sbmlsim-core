"""PEtab v2 problems read, simulated and fitted in Rust (since 0.38.0).

The crate `sbmlsim-petab` reads, simulates and fits them.

A problem is read from its YAML file and its tables, the math of its observables, noise
formulas and conditions is compiled into its model, every experiment is one simulation of the
engine and the log-likelihood, `chi2` and the log priors are the ones of the specification of
PEtab v2:

```python
from sbmlsim_core import petab

problem = petab.Problem.from_yaml("problem.yaml")
evaluation = problem.evaluate()  # at the nominal values of the parameter table
print(evaluation["llh"], evaluation["chi2"])
answer = problem.fit({"algorithm": "trust_region", "max_iterations": 200})
print(dict(zip(problem.parameters, answer["x"])), answer["objective"])
```

The prediction bands of an ensemble of points, the samples of the posterior after their
burn-in, the points of the profiles below their threshold or the best runs of a multistart,
are `Problem.predict_ensemble`; the functions `ensemble_from_sample`,
`ensemble_from_profiles` and `ensemble_from_runs` take the members out of the answers of
`sample`, `profile` and `fit`:

```python
answer = problem.sample(fit["x"], samples=5000, proposal={"cov0": 1e-3})
members = petab.ensemble_from_sample(answer, thin=10)
bands = problem.predict_ensemble(members, levels=(0.68, 0.95), noise=True)
```

See the page PEtab of the documentation for what is supported.
"""

from collections.abc import Mapping, Sequence
from typing import Any

import numpy as np

from sbmlsim_core._core import FIT_CONVERGED
from sbmlsim_core._core import PetabProblem as Problem
from sbmlsim_core._core import petab_formula_mathml as formula_mathml
from sbmlsim_core._core import petab_manifest as read_manifest
from sbmlsim_core._core import petab_render as render
from sbmlsim_core._core import petab_rows as read_table

__all__ = [
    "Problem",
    "ensemble_from_profiles",
    "ensemble_from_runs",
    "ensemble_from_sample",
    "formula_mathml",
    "read_manifest",
    "read_table",
    "render",
]


def ensemble_from_sample(
    answer: Mapping[str, Any], *, burn_in: int | None = None, thin: int = 1
) -> np.ndarray:
    """Get the members of an ensemble from the samples of `Problem.sample`.

    The members are the samples in the units of the model (`values`, not `x` of the space of
    the sampling) of the chains of the posterior (those of `beta` 1, not the hotter chains of
    a tempering), without the first `burn_in` samples of every chain (the `burn_in` of the
    diagnostics without) and then every `thin`-th sample, chain after chain.

    Args:
        answer: the answer of `Problem.sample`.
        burn_in: the samples of every chain to drop, the burn-in of the Geweke test without.
        thin: keep every `thin`-th sample after the burn-in.

    Returns:
        The members, an array of the shape `(members, parameters)`.

    Raises:
        ValueError: for a `thin` below 1 or a negative `burn_in`.
    """
    if thin < 1:
        raise ValueError(f"a thinning keeps every n-th sample, n >= 1, not {thin}")
    if burn_in is None:
        burn_in = int(answer["diagnostics"]["burn_in"])
    if burn_in < 0:
        raise ValueError(f"the burn-in is not negative, not {burn_in}")
    values = np.asarray(answer["values"], dtype=float)
    betas = np.asarray(answer["betas"], dtype=float)
    chains = [
        values[k, burn_in::thin] for k in range(values.shape[0]) if betas[k] == 1.0
    ]
    if not chains:
        return np.empty((0, values.shape[-1]))
    return np.concatenate(chains, axis=0)


def ensemble_from_profiles(
    profiles: Mapping[str, Any], *, threshold: float | None = None
) -> np.ndarray:
    """Get the members of an ensemble from the profile likelihood of `Problem.profile`.

    The members are the point of the analysis and every point of the profiles (`paths`, every
    estimated parameter in the units of the model) whose objective is at most `threshold`,
    each once: the points of the confidence region of the level of the profiles.

    Args:
        profiles: the answer of `Problem.profile`.
        threshold: the largest objective of a member, the `threshold` of the profiles (the
            lowest objective and half the chi-squared quantile of their level) without.

    Returns:
        The members, an array of the shape `(members, parameters)`.
    """
    if threshold is None:
        threshold = float(profiles["threshold"])
    x = [float(v) for v in profiles["x"]]
    members: list[list[float]] = []
    seen: set[tuple[float, ...]] = set()

    def add(point: Sequence[float]) -> None:
        key = tuple(float(v) for v in point)
        if key not in seen:
            seen.add(key)
            members.append(list(key))

    found = profiles["profiles"]
    at_x = float(found[0]["objective"]) if found else float(profiles["minimum"])
    if at_x <= threshold:
        add(x)
    for profile in found:
        for objective, point in zip(
            profile["objectives"], profile["paths"], strict=True
        ):
            objective = float(objective)
            if np.isfinite(objective) and objective <= threshold:
                add(point)
    return np.asarray(members, dtype=float).reshape(len(members), len(x))


def ensemble_from_runs(
    runs: Sequence[Mapping[str, Any]],
    *,
    delta: float = float("inf"),
    converged: bool = False,
) -> np.ndarray:
    """Get the members of an ensemble from the runs of a multistart.

    The members are the final points `x` of the runs whose `objective` is finite and at most
    `delta` above the best one, from the best one up. `delta` is, as pyPESTO's `rel_cutoff`,
    an objective: half the chi-squared quantile of a level, `scipy.stats.chi2.ppf(0.95, 1) / 2
    = 1.92` for a pointwise 95 % region; every run with a finite objective without. With
    `converged`, only the runs whose optimizer converged (a `status` of
    `sbmlsim_core.FIT_CONVERGED`) are members, and the best one is the best of them.

    Args:
        runs: the answers of `Problem.fit`, each with `x` and `objective` (and `status`).
        delta: how far above the best objective a member may be.
        converged: whether only the runs whose optimizer converged are members.

    Returns:
        The members, an array of the shape `(members, parameters)`.
    """
    finite = [
        (float(run["objective"]), list(run["x"]))
        for run in runs
        if run.get("objective") is not None
        and np.isfinite(float(run["objective"]))
        and (not converged or run.get("status") in FIT_CONVERGED)
    ]
    if not finite:
        return np.empty((0, 0))
    best = min(objective for objective, _ in finite)
    kept = sorted(
        (run for run in finite if run[0] - best <= delta), key=lambda run: run[0]
    )
    return np.asarray([x for _, x in kept], dtype=float)
