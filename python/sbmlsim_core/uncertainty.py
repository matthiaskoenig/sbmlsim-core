"""The propagation of uncertainty and the moments of an uncertain value in Rust (since 0.46.0).

The crate `sbmlsim-sampling` (`propagation`, `uncertain`), the numbers of
`sbmlsim.uncertainty.propagation` and of `Uncertain.mean()`/`Uncertain.sd()` of sbmlsim, with
their values and their errors.

- `Propagation(request)` is the propagation of uncertain values through simulations as an
  ask/tell driver, the contract `propagation/1`. It knows no simulation: `ask()` gives the draws
  of a block of a scenario (the values of a dimension `draw` of a scan, with common random
  numbers in every scenario), the caller simulates them and `tell(start, stop, outputs)` gives
  the outputs of the block in every scenario, one value per draw (a failed draw NaN). The driver
  decides to stop or to double (the adaptive number of draws until the half widths of the 95 %
  intervals of the mean, the standard deviation and the 5 % and 95 % quantiles of every output
  are at most `rel_tol` times its standard deviation, JCGM 101, and every hypothesis is
  decided) and gives the `summary` with the Monte Carlo errors, the `report` of the hypotheses
  (the anytime-valid statements, at the level of Bonferroni of their report), the `record` and
  the `rounds`. Checkpoints, scans and their results stay with the caller.
- `uncertain_moments(distribution, unit=None)` is the mean and the standard deviation of a
  distribution in the unit of an uncertain value: the closed forms of a normal and a log-normal
  distribution, the values of an empirical one, else the integrals of its quantile function
  over the unit interval (an adaptive Gauss-Kronrod rule, where sbmlsim used
  `scipy.integrate.quad`, within 1e-9 relative of it).

The request of `Propagation` is a mapping of `scenarios`, `variables` (`{key, distribution,
by_scenario}` and the fields `targets`, `kind`, `source` the record keeps), `covariance` (a list
of `Covariance.to_dict()`), `references` (scenario to key to the reference of a relative
distribution), `design` (`DESIGNS`), `seed`, `n`, `block_size`, `rel_tol`, `n_start`, `n_max`,
`outputs`, `hypotheses` (a list of `Hypothesis.to_dict()`, the bounds in the unit of the output),
`adjust`, `units`/`short_units` of the outputs and `unit_definitions`, the units the host defines
(name to expression in the order of their definitions, `units` of `scan/1`, since 0.46.0), which
every quantity of the propagation converts with; a request without a seed gets one drawn here,
of 64 bits, which the record keeps. The draws of a Sobol' and of a random design are the bits of
sbmlsim 0.56, a Latin hypercube draws from the streams of sbmlsim-core.
"""

import logging
import secrets
from collections.abc import Mapping, Sequence
from typing import Any

import numpy
import numpy.typing

from sbmlsim_core._core import UNCERTAINTY_DESIGNS as DESIGNS
from sbmlsim_core._core import UNCERTAINTY_MARGIN as MARGIN
from sbmlsim_core._core import (
    UNCERTAINTY_MOMENTS_MAX_INTERVALS as MOMENTS_MAX_INTERVALS,
)
from sbmlsim_core._core import UNCERTAINTY_MOMENTS_RTOL as MOMENTS_RTOL
from sbmlsim_core._core import (
    UNCERTAINTY_MOMENTS_WARN_TOLERANCE as MOMENTS_WARN_TOLERANCE,
)
from sbmlsim_core._core import UNCERTAINTY_N_MAX as N_MAX
from sbmlsim_core._core import UNCERTAINTY_N_START as N_START
from sbmlsim_core._core import UNCERTAINTY_PROPAGATION_CONTRACT as PROPAGATION_CONTRACT
from sbmlsim_core._core import UNCERTAINTY_QUANTILES as QUANTILES
from sbmlsim_core._core import UNCERTAINTY_REL_TOL as REL_TOL
from sbmlsim_core._core import UncertaintyPropagation, uncertainty_moments

__all__ = [
    "DESIGNS",
    "MARGIN",
    "MOMENTS_MAX_INTERVALS",
    "MOMENTS_RTOL",
    "MOMENTS_WARN_TOLERANCE",
    "N_MAX",
    "N_START",
    "PROPAGATION_CONTRACT",
    "QUANTILES",
    "REL_TOL",
    "Propagation",
    "uncertain_moments",
]


logger = logging.getLogger(__name__)


def _plain(value: Any) -> Any:
    """A value of a request with the arrays and numbers of numpy as lists and numbers."""
    if isinstance(value, Mapping):
        return {key: _plain(item) for key, item in value.items()}
    if isinstance(value, list | tuple):
        return [_plain(item) for item in value]
    if isinstance(value, numpy.ndarray | numpy.generic):
        return value.tolist()
    return value


class Propagation:
    """A propagation of uncertain values of a request `propagation/1`, see the module.

    Raises:
        ValueError: for a request sbmlsim refuses, with its message.
        TypeError: for a field the request does not have or a value of another type.
    """

    def __init__(self, request: Mapping[str, Any]) -> None:
        """Open the propagation of a request, a seed of 64 bits drawn without one."""
        plain = _plain(request)
        if isinstance(plain, dict) and plain.get("seed") is None:
            plain["seed"] = secrets.randbits(64)
        self._core = UncertaintyPropagation(plain)

    def ask(self) -> dict[str, Any]:
        """The next ask.

        Returns:
            `{"kind": "draws", "scenario", "start", "stop", "values"}`, the draws of a block of
            a scenario with the values of every variable as `{"values": array, "unit": str |
            None}`; `{"kind": "pending", "blocks": [(start, stop), ...]}`, the blocks whose
            outputs the propagation waits for; or `{"kind": "done"}`.
        """
        return self._core.ask()

    def tell(
        self,
        start: int,
        stop: int,
        outputs: Mapping[str, Mapping[str, numpy.typing.ArrayLike]],
    ) -> None:
        """Tell the outputs of the draws `start..stop` in every scenario.

        Args:
            start: the first draw of the block.
            stop: the draw after its last one.
            outputs: scenario to output to its value per draw, a failed draw NaN; the outputs
                of the first tell and their order are the outputs of the propagation.

        Raises:
            ValueError: for a block which was not asked for or was told, outputs which do not
                fit it, and the errors of the judgement of a round of the adaptive number of
                draws (an output without a draw which did not fail or with infinite draws).
        """
        self._core.tell(start, stop, outputs)

    def summary(
        self,
        outputs: Sequence[str] | None = None,
        quantiles: Sequence[float] = tuple(QUANTILES),
        level: float = 0.95,
    ) -> list[dict[str, Any]]:
        """The summaries of outputs with their Monte Carlo errors, `UncertaintyResult.summary`.

        Returns:
            A row per scenario and output: `scenario`, `output`, `unit`, `n`, `n_failed`,
            `mean`, `mean_se`, `sd`, `sd_se` and per quantile `q<q>`, `q<q>_low`, `q<q>_high`.
        """
        return self._core.summary(
            None if outputs is None else list(outputs), list(quantiles), level
        )

    def report(self) -> list[dict[str, Any]]:
        """The report of the hypotheses, `TestReport.table()` of sbmlsim, a row each."""
        return self._core.report()

    def record(self) -> dict[str, Any]:
        """The record: seed, design, number of draws, tolerance, history, variables, ...."""
        return self._core.record()

    def rounds(self) -> list[dict[str, Any]]:
        """The rounds of the adaptive number of draws: their precision and decisions."""
        return self._core.rounds()

    @property
    def warnings(self) -> list[str]:
        """The warnings of the propagation, which sbmlsim logs."""
        return self._core.warnings

    @property
    def n(self) -> int:
        """The number of draws: `n`, or the draws of the rounds so far."""
        return self._core.n

    @property
    def outputs(self) -> list[str]:
        """The outputs told, in the order of the first tell."""
        return self._core.outputs


def uncertain_moments(
    distribution: Mapping[str, Any],
    unit: str | None = None,
    *,
    units: Mapping[str, str] | None = None,
    log: logging.Logger | None = None,
) -> tuple[float, float]:
    """The mean and the standard deviation of a distribution in the unit of a value.

    Args:
        distribution: the dictionary of the distribution (`to_dict` of sbmlsim).
        unit: the unit of the uncertain value, `None` for a number.
        units: the units the host defines, name to expression in the order of their
            definitions, which the quantities convert with (since 0.46.0).
        log: the logger of the host the warnings are logged on (sbmlsim gives
            `sbmlsim.uncertainty.quantity`), the logger of this module without.

    An integral which does not reach the tolerance of `scipy.integrate.quad`
    (`MOMENTS_WARN_TOLERANCE`) within `MOMENTS_MAX_INTERVALS` subintervals is logged as a warning
    of the logger `sbmlsim_core.uncertainty` (or of `log`), as `quad` warns, and its estimate
    returned.

    Raises:
        ValueError: for a quantity which does not fit the unit, and a relative distribution.
    """
    mean, sd, warnings = uncertainty_moments(
        _plain(distribution), unit, units=None if units is None else dict(units)
    )
    for warning in warnings:
        (logger if log is None else log).warning("%s", warning)
    return mean, sd
