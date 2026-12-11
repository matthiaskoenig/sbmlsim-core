"""The samplers of `sample/1` against pyPESTO and against the posterior by quadrature.

    uv pip install --python .venv/bin/python -e . pypesto emcee
    .venv/bin/python scripts/mcmc_pypesto.py

Samples the conversion problem of the live demo (`docs/demo/conversion`, `k1` and `k2` on
`log10` within `[-2, 1]`), without priors and with a normal prior on `k1` and a log-normal one on
`k2`, with every method of `PetabProblem.sample` and with the samplers of pyPESTO on the same
posterior (`AdaptiveMetropolisSampler`, `ParallelTemperingSampler`,
`AdaptiveParallelTemperingSampler`, `EmceeSampler`), whose objective is the negative
`unnorm_log_posterior` of the same evaluation. The reference is the mean and the standard
deviation of the posterior by quadrature on a grid of 161 x 161 points over eight standard
deviations around the mode. A sampler agrees when its mean is within a few Monte Carlo standard
errors of the reference (`z`, the standard deviation over the square root of the effective
sample size of emcee's estimator) and its standard deviation within a few percent; the script
fails on `|z| > 4` or a standard deviation off by more than 10%. With the priors it also checks
that the log prior of an evaluation is the one of pyPESTO's `NegLogParameterPriors` on `log10`
(the density at the value of the parameter, without the Jacobian).

Not part of CI: pyPESTO and emcee are no dependencies of the repository. See the page Posterior
sampling of the documentation for a run.
"""

import shutil
import sys
import tempfile
from pathlib import Path

import emcee
import numpy as np
import pypesto
import pypesto.sample as ps
from pypesto.objective.priors import NegLogParameterPriors, get_parameter_prior_dict
from sbmlsim_core import petab

DEMO = Path(__file__).resolve().parent.parent / "docs" / "demo" / "conversion"
PRIORS = (
    "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution"
    "\tpriorParameters\n"
    "k1\t0.01\t10\t0.6\ttrue\tnormal\t0.5;0.05\n"
    "k2\t0.01\t10\t0.25\ttrue\tlog-normal\t-1.2;0.2\n"
)
COV0 = 1e-4
WALKERS = 6
MAX_Z = 4.0
MAX_STD = 0.1


def problem_of(priors: bool, directory: Path) -> petab.Problem:
    """The conversion problem, with the priors of `PRIORS` or without priors."""
    target = directory / ("priors" if priors else "plain")
    shutil.copytree(DEMO, target)
    if priors:
        (target / "parameters.tsv").write_text(PRIORS)
    return petab.Problem.from_yaml(str(target / "problem.yaml"))


def log_posterior(problem: petab.Problem, y: np.ndarray) -> float:
    """The unnormalized log posterior at a point of the space of the sampling (log10)."""
    return problem.evaluate(list(10.0**y))["unnorm_log_posterior"]


def reference(
    problem: petab.Problem, mode: np.ndarray, width: np.ndarray, n: int = 161
) -> tuple[np.ndarray, np.ndarray]:
    """The mean and the standard deviation of the posterior by quadrature on a grid."""
    axes = [
        np.linspace(m - 8 * w, m + 8 * w, n) for m, w in zip(mode, width, strict=True)
    ]
    grid = np.array(
        [[log_posterior(problem, np.array([a, b])) for b in axes[1]] for a in axes[0]]
    )
    p = np.exp(grid - grid.max())
    p /= p.sum()
    edge = max(p[0].max(), p[-1].max(), p[:, 0].max(), p[:, -1].max())
    assert edge < 1e-8, f"the grid misses {edge:.1e} of the posterior at its edge"
    a, b = np.meshgrid(axes[0], axes[1], indexing="ij")
    mean = np.array([(p * a).sum(), (p * b).sum()])
    variance = [(p * (a - mean[0]) ** 2).sum(), (p * (b - mean[1]) ** 2).sum()]
    return mean, np.sqrt(np.array(variance))


def moments(name: str, chains: np.ndarray) -> dict:
    """The mean, the standard deviation and the Monte Carlo error of chains (chains, n, d)."""
    flat = chains.reshape(-1, chains.shape[-1])
    # the time of an ensemble is the one of the mean of its walkers, as emcee estimates it
    series = chains.mean(axis=0) if chains.shape[0] > 1 else chains[0]
    tau = emcee.autocorr.integrated_time(series, quiet=True)
    ess = flat.shape[0] / tau
    std = flat.std(axis=0)
    return {
        "name": name,
        "mean": flat.mean(axis=0),
        "std": std,
        "se": std / np.sqrt(ess),
    }


def ours(problem: petab.Problem, x0: np.ndarray, method: str, samples: int) -> dict:
    """A sampling of sbmlsim-core: the posterior chain, or every walker, after its burn-in."""
    proposal = None if method == "ensemble" else {"cov0": COV0}
    answer = problem.sample(
        list(10.0**x0), method=method, samples=samples, seed=1, proposal=proposal
    )
    burn_in = answer["diagnostics"]["burn_in"]
    x = answer["x"] if method == "ensemble" else answer["x"][:1]
    return moments(f"sbmlsim-core {method}", x[:, burn_in:])


def theirs(problem: petab.Problem, x0: np.ndarray, name: str, samples: int) -> dict:
    """A sampling of pyPESTO of the same posterior, after its Geweke burn-in."""
    options = {"cov0": COV0 * np.eye(len(x0))}
    sampler = {
        "AdaptiveMetropolis": lambda: ps.AdaptiveMetropolisSampler(options=options),
        "ParallelTempering": lambda: ps.ParallelTemperingSampler(
            internal_sampler=ps.AdaptiveMetropolisSampler(options=options), n_chains=4
        ),
        "AdaptiveParallelTempering": lambda: ps.AdaptiveParallelTemperingSampler(
            internal_sampler=ps.AdaptiveMetropolisSampler(options=options), n_chains=4
        ),
        "Emcee": lambda: ps.EmceeSampler(nwalkers=WALKERS),
    }[name]()
    lower, upper = problem.bounds
    objective = pypesto.Objective(fun=lambda y: -log_posterior(problem, np.asarray(y)))
    pproblem = pypesto.Problem(
        objective=objective, lb=np.log10(lower), ub=np.log10(upper)
    )
    result = ps.sample(pproblem, n_samples=samples, sampler=sampler, x0=x0)
    ps.geweke_test(result)
    burn_in = result.sample_result.burn_in
    trace = result.sample_result.trace_x
    if name == "Emcee":  # one chain of the walkers of every iteration after each other
        x = trace[0, burn_in:].reshape(-1, WALKERS, trace.shape[-1]).transpose(1, 0, 2)
    else:
        x = trace[:1, burn_in:]
    return moments(f"pyPESTO {name}", x)


def prior_difference(problem: petab.Problem) -> float:
    """The largest difference of the log prior of an evaluation and of pyPESTO's priors."""
    priors = NegLogParameterPriors(
        [
            get_parameter_prior_dict(0, "normal", [0.5, 0.05], "log10"),
            get_parameter_prior_dict(1, "logNormal", [-1.2, 0.2], "log10"),
        ]
    )
    points = np.random.default_rng(0).uniform(-1.5, 0.5, size=(50, 2))
    return max(
        abs(problem.evaluate(list(10.0**y))["log_prior"] + priors(y)) for y in points
    )


def main() -> int:
    """Samples both problems with both libraries; 1 when a sampler does not agree."""
    failures = []
    with tempfile.TemporaryDirectory() as directory:
        for priors in (False, True):
            problem = problem_of(priors, Path(directory))
            fit = np.log10(problem.fit()["x"])
            print(f"\nthe conversion problem {'with' if priors else 'without'} priors")
            if priors:
                difference = prior_difference(problem)
                print(f"log prior against pyPESTO: largest difference {difference:.1e}")
                if difference > 1e-10:
                    failures.append(
                        f"the log prior differs from pyPESTO's by {difference}"
                    )
            results = [
                ours(problem, fit, "adaptive_metropolis", 20000),
                ours(problem, fit, "parallel_tempering", 10000),
                ours(problem, fit, "adaptive_parallel_tempering", 10000),
                ours(problem, fit, "ensemble", 3000),
            ]
            mean, std = reference(problem, results[0]["mean"], results[0]["std"])
            results += [
                theirs(problem, fit, "AdaptiveMetropolis", 20000),
                theirs(problem, fit, "ParallelTempering", 10000),
                theirs(problem, fit, "AdaptiveParallelTempering", 10000),
                theirs(problem, fit, "Emcee", 3000),
            ]
            print(f"reference: mean {mean}, standard deviation {std}")
            print(
                f"{'sampler':40s} {'z k1':>6s} {'z k2':>6s} {'std k1':>7s} {'std k2':>7s}"
            )
            for result in results:
                z = (result["mean"] - mean) / result["se"]
                ratio = result["std"] / std
                print(
                    f"{result['name']:40s} {z[0]:6.2f} {z[1]:6.2f} {ratio[0]:7.3f} {ratio[1]:7.3f}"
                )
                if np.any(np.abs(z) > MAX_Z) or np.any(np.abs(ratio - 1) > MAX_STD):
                    failures.append(
                        f"{result['name']}: z {z}, standard deviation {ratio}"
                    )
    for failure in failures:
        print(f"FAILED {failure}", file=sys.stderr)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
