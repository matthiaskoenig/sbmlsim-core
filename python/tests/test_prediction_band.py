"""The prediction band of a fitted error model, `sbmlsim_core.stats.prediction_band`.

Known answers of every kind for one draw, the mixture of separated draws as the root of its
distribution function, the members which are none, and the coverage of synthetic observations.
"""

import math

import numpy as np
import pytest
from sbmlsim_core import stats

Z = float(stats.norm_ppf(0.975))


@pytest.mark.parametrize(
    ("kind", "parameters", "low", "high"),
    [
        ("additive", {"a": 0.5}, 3.0 - Z * 0.5, 3.0 + Z * 0.5),
        ("proportional", {"b": 0.2}, 3.0 - Z * 0.6, 3.0 + Z * 0.6),
        (
            "combined",
            {"a": 0.5, "b": 0.2},
            3.0 - Z * math.sqrt(0.25 + 0.36),
            3.0 + Z * math.sqrt(0.25 + 0.36),
        ),
        ("log", {"s": 0.3}, 3.0 * math.exp(-Z * 0.3), 3.0 * math.exp(Z * 0.3)),
    ],
)
def test_one_draw_is_the_quantile_of_its_noise(
    kind: str, parameters: dict[str, float], low: float, high: float
) -> None:
    band = stats.prediction_band([[3.0]], kind, [0.025, 0.975], **parameters)
    assert band.shape == (2, 1)
    assert band[0, 0] == pytest.approx(low, rel=1e-14)
    assert band[1, 0] == pytest.approx(high, rel=1e-14)


def test_equal_draws_are_one_draw_and_a_mixture_solves_its_distribution() -> None:
    one = stats.prediction_band([[2.0, 4.0]], "log", [0.05, 0.95], s=0.4)
    many = stats.prediction_band(
        np.tile([2.0, 4.0], (50, 1)), "log", [0.05, 0.95], s=0.4
    )
    np.testing.assert_allclose(many, one, rtol=1e-12)
    # two draws far apart: (F1(y) + F2(y)) / 2 is the probability at the quantile
    band = stats.prediction_band([[0.0], [10.0]], "additive", [0.05, 0.95], a=1.0)
    for q, y in zip((0.05, 0.95), band[:, 0], strict=True):
        cdf = (stats.norm_cdf(y) + stats.norm_cdf(y - 10.0)) / 2.0
        assert cdf == pytest.approx(q, rel=1e-12)


def test_draws_which_are_no_members_are_left_out() -> None:
    alone = stats.prediction_band([[2.0]], "log", [0.05, 0.95], s=0.3)
    found = stats.prediction_band(
        [[np.nan], [2.0], [0.0], [-1.0]], "log", [0.05, 0.95], s=0.3
    )
    np.testing.assert_array_equal(found, alone)
    found = stats.prediction_band(
        [[0.0, 1.0], [np.nan, 2.0]], "log", [0.05, 0.95], s=0.3
    )
    assert np.isnan(found[:, 0]).all()
    assert np.isfinite(found[:, 1]).all()


def test_a_narrow_member_does_not_stall_the_root() -> None:
    """A Newton step on a member of a tiny scale is no root."""
    narrow = stats.prediction_band(
        [[-1.0], [1e-17], [1.0], [1.0], [1.0]], "proportional", [0.5], b=1.0
    )
    point = stats.prediction_band(
        [[-1.0], [0.0], [1.0], [1.0], [1.0]], "proportional", [0.5], b=1.0
    )
    assert narrow[0, 0] == pytest.approx(point[0, 0], rel=1e-12)
    assert point[0, 0] == pytest.approx(0.1806, abs=1e-4)


@pytest.mark.parametrize("kind", ["additive", "proportional", "combined", "log"])
def test_the_coverage_of_synthetic_observations_is_the_level(kind: str) -> None:
    rng = np.random.default_rng(11)
    draws, times = 100, 3
    f = (
        5.0
        * np.exp(0.2 * rng.standard_normal((draws, times)))
        * np.array([1.0, 0.3, 2.0])
    )
    a, b, s = 0.4, 0.15, 0.3
    band = stats.prediction_band(f, kind, [0.05, 0.95], a=a, b=b, s=s)
    n = 200_000
    picked = f[rng.integers(draws, size=n), :]
    z = rng.standard_normal((n, times))
    sd = {
        "additive": a + 0.0 * picked,
        "proportional": b * np.abs(picked),
        "combined": np.sqrt(a**2 + (b * picked) ** 2),
    }
    y = picked * np.exp(s * z) if kind == "log" else picked + sd[kind] * z
    coverage = ((band[0] <= y) & (y <= band[1])).mean(axis=0)
    np.testing.assert_allclose(coverage, 0.9, atol=0.004)


def test_refuses_what_is_no_band() -> None:
    with pytest.raises(ValueError, match="The kind of an error model is one of"):
        stats.prediction_band([[1.0]], "poisson", [0.5])
    with pytest.raises(
        ValueError, match="'s' of an error model is finite and not negative"
    ):
        stats.prediction_band([[1.0]], "log", [0.5], s=-0.1)
    with pytest.raises(ValueError, match=r"in \(0, 1\)"):
        stats.prediction_band([[1.0]], "log", [1.0], s=0.1)
    with pytest.raises(ValueError, match="matrix of the draws by the times"):
        stats.prediction_band([1.0, 2.0], "log", [0.5], s=0.1)
