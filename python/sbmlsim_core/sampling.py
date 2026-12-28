"""The sampling of sbmlsim: designs, distributions, the distrib grammar and domains in Rust.

The crate `sbmlsim-sampling` (since 0.46.0), the numbers of `sbmlsim.simulation.sampling`,
`sbmlsim.distrib` and `sbmlsim.domains` with their values and their errors: a value sbmlsim
refuses raises the exception of sbmlsim with its message (a `ValueError`, a `TypeError` of a
field a distribution does not have, an `OverflowError` of an `exp` past the largest double).

- the designs of a scan, the contract `design/1`: `design(request)` gives the values of every
  target of a design (`local`, `random`, `lhs`, `sobol`, `fast`, `morris`, `population`,
  `fit_parameters`, `profile_parameters`, `posterior_parameters`, `sample_parameters`,
  `fit_repeats`, `METHODS`),
  the labels of its points, the coordinates of a population, the record (sbmlsim's
  `Design.to_dict()` with `generator`, `GENERATOR`) and the warnings sbmlsim logs.
  `unit_cube(record, d)` recreates the points of the unit cube of a recorded design of
  `CUBE_METHODS`; a record of `random` or `lhs` without the generator of sbmlsim-core, written
  by sbmlsim 0.56 with the generators of numpy, is refused. `profile_density` and
  `draw_profile` are the density of a profile and its inversion of `profile_parameters`. The
  designs draw from the streams of sbmlsim-core: a seed gives the same points on every target,
  and `random`, `lhs`, `population` and the designs of a fit give other points for a seed than
  sbmlsim 0.56 gave with numpy. The references of a design (the values of its targets after
  the pre-initialization) are computed by the engine core, see `sbmlsim_core.scan.references`;

- the distributions: a distribution is the dictionary of its `to_dict` of sbmlsim
  (`{"type": "Normal", "mean": 1.0, "sd": 0.5, "cv": None}`; the types are `TYPES`), a
  number of it a float, an int or a quantity `{"value": 2.0, "unit": "milligram"}`.
  `ppf(distribution, u, reference=None)` gives the values at the probabilities `u` and their
  unit, `cdf(distribution, x, reference=None)` the probabilities of values in the unit of the
  distribution, `unit` the unit, `is_relative` whether the location is the reference of the
  target (which a relative distribution needs, a number or a quantity), `normalize` the
  dictionary checked as sbmlsim checks a distribution it creates (the values of an empirical
  distribution sorted) and `distribution_text` its `repr` in sbmlsim. The probabilities 0 and
  1 of an unbounded distribution are clipped to `EPS` from the ends of the unit interval;
- the formulas of distrib of the fitted parameters (`normal(mean, sd[, lower, upper])`,
  `lognormal(mu, sigma[, lower, upper])`, `uniform(lower, upper)`, `ARGUMENTS`):
  `parse_distrib`, `support` and `distribution_from_formula`, the dictionary of the
  distribution of a formula (a lognormal of a sigma of at least `MAX_SIGMA` refused);
- the domains: a domain is the dictionary `{"lower", "upper", "values"}` with the value set
  `continuous` (the default), `integer` or `boolean` (`VALUE_SET_URL`). `domain` checks one,
  `domains` reads the ones the parameters, compartments and species of an SBML model state
  with distrib (an uncertainty named `DOMAIN` with a span of the type `range`), `clip` moves a
  value or an interval onto a domain, `contains` tells whether it accepts a value and
  `domain_text` writes its interval notation. An interval of an integer or boolean domain which
  `clip` widens onto the integers is logged as a warning of the logger `sbmlsim_core.sampling`,
  as sbmlsim logs it.

The units a host defines (sbmlsim's `define_unit`, a unit of a model whose factor is no prefix),
which the registry of pint of sbmlsim-core does not have, are given as `units`, a dictionary of
names to expressions in the order of their definitions (as `units` of `scan/1`): the field
`units` of a request of `design`, the keyword `units` of `ppf`, `cdf`, `unit`, `is_relative`,
`normalize` and `distribution_text`. Every quantity of the call converts with them, so a bound
in `milliIU_x` of a distribution in `IU_x` converts; a definition the registry refuses is a
`ValueError` naming the unit.

An array of probabilities or values of any shape is read in the order numpy ravels it and the
values come back as an array of its shape. The numbers are the bits of sbmlsim where it
computes with the same operations (the uniform, normal, truncated, empirical and fixed
distributions) and within 4 units in the last place where numpy computed a logarithm, a power
or an exponential (the log-uniform and the log-normal distributions).
"""

import logging
import os
import secrets
from collections.abc import Mapping
from pathlib import Path
from typing import Any, overload

import numpy
import numpy.typing

from sbmlsim_core._core import SAMPLING_ARGUMENTS as ARGUMENTS
from sbmlsim_core._core import SAMPLING_CUBE_METHODS as CUBE_METHODS
from sbmlsim_core._core import SAMPLING_DESIGN_CONTRACT as DESIGN_CONTRACT
from sbmlsim_core._core import SAMPLING_DOMAIN as DOMAIN
from sbmlsim_core._core import SAMPLING_EPS as EPS
from sbmlsim_core._core import SAMPLING_GENERATOR as GENERATOR
from sbmlsim_core._core import SAMPLING_MAX_REDRAWS as MAX_REDRAWS
from sbmlsim_core._core import SAMPLING_MAX_SIGMA as MAX_SIGMA
from sbmlsim_core._core import SAMPLING_METHODS as METHODS
from sbmlsim_core._core import SAMPLING_REFERENCE as REFERENCE
from sbmlsim_core._core import SAMPLING_TAIL_POINTS as TAIL_POINTS
from sbmlsim_core._core import SAMPLING_TAIL_RISE as TAIL_RISE
from sbmlsim_core._core import SAMPLING_TYPES as TYPES
from sbmlsim_core._core import (
    SAMPLING_UNCERTAINTY_DIMENSION as UNCERTAINTY_DIMENSION,
)
from sbmlsim_core._core import SAMPLING_VALUE_SET_URL as VALUE_SET_URL
from sbmlsim_core._core import sampling_cdf as cdf
from sbmlsim_core._core import (
    sampling_clip_interval,
    sampling_clip_value,
    sampling_design,
    sampling_domains,
    sampling_local_index,
    sampling_unit_cube,
)
from sbmlsim_core._core import sampling_contains as contains
from sbmlsim_core._core import (
    sampling_distribution_from_formula as distribution_from_formula,
)
from sbmlsim_core._core import sampling_distribution_text as distribution_text
from sbmlsim_core._core import sampling_domain as domain
from sbmlsim_core._core import sampling_domain_text as domain_text
from sbmlsim_core._core import sampling_draw_profile as draw_profile
from sbmlsim_core._core import sampling_is_relative as is_relative
from sbmlsim_core._core import sampling_normalize as normalize
from sbmlsim_core._core import sampling_parse_distrib as parse_distrib
from sbmlsim_core._core import sampling_ppf as ppf
from sbmlsim_core._core import sampling_profile_density as profile_density
from sbmlsim_core._core import sampling_support as support
from sbmlsim_core._core import sampling_unit as unit

__all__ = [
    "ARGUMENTS",
    "CUBE_METHODS",
    "DESIGN_CONTRACT",
    "DOMAIN",
    "EPS",
    "GENERATOR",
    "MAX_REDRAWS",
    "MAX_SIGMA",
    "METHODS",
    "REFERENCE",
    "TAIL_POINTS",
    "TAIL_RISE",
    "TYPES",
    "UNCERTAINTY_DIMENSION",
    "VALUE_SET_URL",
    "cdf",
    "clip",
    "contains",
    "design",
    "distribution_from_formula",
    "distribution_text",
    "domain",
    "domain_text",
    "domains",
    "draw_profile",
    "is_relative",
    "local_index",
    "normalize",
    "parse_distrib",
    "ppf",
    "profile_density",
    "support",
    "unit",
    "unit_cube",
]

logger = logging.getLogger(__name__)

#: the message of an SBML which is no model, which names the SBML it was given
_NO_MODEL = "The SBML is no SBML model, it states no domains."


def domains(sbml: str | os.PathLike[str]) -> dict[str, dict[str, Any]]:
    """The domains of the parameters, compartments and species of a model, by their ids.

    The parameters first, then the compartments and the species, each in the order of the
    document, as `sbmlsim.domains.domains` gives them; only the top-level model is read.

    Args:
        sbml: the SBML of the model itself or the path of its file.

    Returns:
        The domain `{"lower", "upper", "values"}` of every element which states one.

    Raises:
        FileNotFoundError: for a path which is no file.
        ValueError: for an SBML which is no model, and for a domain which accepts no value.
    """
    if isinstance(sbml, str) and sbml.lstrip().startswith("<"):
        return sampling_domains(sbml)
    path = Path(sbml)
    if not path.is_file():
        raise FileNotFoundError(f"The SBML file '{sbml}' does not exist.")
    try:
        return sampling_domains(path.read_text(encoding="utf-8"))
    except ValueError as error:
        if str(error) != _NO_MODEL:
            raise
        raise ValueError(f"'{sbml}' is no SBML model, it states no domains.") from None


@overload
def clip(
    domain: dict[str, Any],
    lower: float,
    upper: None = None,
    *,
    log: logging.Logger | None = None,
) -> float: ...
@overload
def clip(
    domain: dict[str, Any],
    lower: float,
    upper: float,
    *,
    log: logging.Logger | None = None,
) -> tuple[float, float]: ...
def clip(
    domain: dict[str, Any],
    lower: float,
    upper: float | None = None,
    *,
    log: logging.Logger | None = None,
) -> float | tuple[float, float]:
    """Move a value or an interval which lies outside a domain onto it, `Domain.clip`.

    A single value is limited to the interval and, for an integer or boolean domain, rounded
    to the nearest integer the domain contains. An interval has each bound limited to the
    domain on its own side, so reversed bounds are returned as they are; an interval of an
    integer or boolean domain which is not reversed has each finite bound widened onto a value
    of the domain, the lower one down and the upper one up, which is logged as a warning on
    `log`, the logger of the host (sbmlsim gives `sbmlsim.domains`), the logger of this module
    without one.

    Raises:
        ValueError: for a single value which is not a number.
    """
    if upper is None:
        return sampling_clip_value(domain, lower)
    low, high, warning = sampling_clip_interval(domain, lower, upper)
    if warning is not None:
        (logger if log is None else log).warning("%s", warning)
    return low, high


def _plain(value: Any) -> Any:
    """A value of a request with the arrays and numbers of numpy as lists and numbers of python."""
    if isinstance(value, Mapping):
        return {key: _plain(item) for key, item in value.items()}
    if isinstance(value, list | tuple):
        return [_plain(item) for item in value]
    if isinstance(value, numpy.ndarray | numpy.generic):
        return value.tolist()
    return value


def design(request: Mapping[str, Any]) -> dict[str, Any]:
    """The design of a scan of a request `design/1`, see the module and the page Sampling.

    The request is a mapping of `method`, `targets` (of `local`), `distributions`, `options`,
    `seed`, `correlation`, `references`, `domains` and `id`; its arrays and numbers of numpy
    are read as lists and numbers. A design which draws and whose request has no `seed` (or
    `None`) gets one drawn here, of 64 bits, which the record keeps.

    Returns:
        `{"values", "labels", "coordinates", "record", "warnings"}`: the values of every target
        and the coordinates of a population as `{"values": array, "unit": str | None}`, the
        labels of the points (`None` for `0..n`), the record of the design and the warnings
        sbmlsim logs, which the caller logs.

    Raises:
        ValueError: for a value sbmlsim refuses, with its message.
        TypeError: for an argument of a type sbmlsim does not take, and for a field or an
            option the design does not have.
    """
    plain = _plain(request)
    if (
        isinstance(plain, dict)
        and plain.get("seed") is None
        and plain.get("method")
        not in (
            "local",
            "fit_repeats",
            "sample_parameters",
        )
    ):
        plain["seed"] = secrets.randbits(64)
    return sampling_design(plain)


def local_index(
    record: Mapping[str, Any],
    labels: list[str] | tuple[str, ...],
    values: numpy.typing.ArrayLike,
    *,
    dim: str = "local",
) -> dict[str, Any]:
    """The local index of the values of the points of a local design (since 0.46.0).

    `sbmlsim.sensitivity.indices.local` without its units: `raw = (y(+) - y(-)) / (2 delta
    p_ref)` and `normalized = (y(+) - y(-)) / (2 delta y_ref)` of every target, a step which
    the design clamped to the domain of its target taken over the values it reached. A target
    whose reference is zero or whose steps were clamped to one value has `NaN` indices, a value
    which is not finite gives a `NaN` index of its element, a zero `y_ref` a `NaN` normalized
    index.

    Args:
        record: the record of the local design (the `record` of `design`).
        labels: the labels of the points of the dimension of the design, in the order of the
            values: `REFERENCE` and `<target>+`, `<target>-` of every target.
        values: the values of the points, the axis of the labels first.
        dim: the name of the dimension, for the message of labels which are not the points of
            the design.

    Returns:
        `{"parameters", "raw", "normalized", "failed"}`: the targets, the indices of the shape
        `(targets, *values.shape[1:])` and the number of elements with a value which is not
        finite.

    Raises:
        ValueError: for a record which is not of a local design, and for labels which are not
            the points of the design (a cut result), with the message of sbmlsim.
    """
    return sampling_local_index(
        _plain(record), [str(label) for label in labels], values, dim=dim
    )


def unit_cube(record: Mapping[str, Any], d: int) -> numpy.typing.NDArray[numpy.float64]:
    """The points of the unit cube of a recorded design of `d` targets, `(n, d)`.

    The points follow from the method, the options and the seed of the record of a design of
    `CUBE_METHODS`, as `sbmlsim.sensitivity.indices.unit_cube` recreates them.

    Raises:
        ValueError: for a record of another method, and for a record of `random` or `lhs`
            without `generator: "sbmlsim-core"`, whose points sbmlsim 0.56 drew with numpy.
    """
    return sampling_unit_cube(_plain(record), d)
