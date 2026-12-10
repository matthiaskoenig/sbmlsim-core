"""Tests of the columns of a chart written as the base64 of their doubles.

Since 0.78.0 `Chart.to_json` writes a column of a line of at least
`DENSE_COLUMN_LENGTH` values as `{"f64": "<base64>"}`, which holds every double
bit for bit and is drawn byte for byte as the arrays of `Chart.spec`.
"""

import base64
import json
import struct
from pathlib import Path

import numpy as np
import pytest
import sbmlsim_core
from sbmlsim_core.chart import (
    DENSE_COLUMN_LENGTH,
    Chart,
    column_values,
    encode_column,
    is_encoded_column,
    plain_spec,
)

AWKWARD = [
    0.0,
    -0.0,
    5e-324,
    -5e-324,
    2.225073858507201e-308,
    2.2250738585072014e-308,
    1.0 / 3.0,
    -2.0 / 3.0,
    0.1 + 0.2,
    1.7976931348623157e308,
    -1.7976931348623157e308,
    1e-300,
]

NAN_BITS = 0x7FF8000000000000


def _bits(values: list[float] | np.ndarray) -> list[int]:
    """Get the bits of doubles."""
    return [struct.unpack("<Q", struct.pack("<d", v))[0] for v in values]


def _decoded_bits(column: dict[str, str]) -> list[int]:
    """Get the bits of the doubles of an encoded column, read without numpy."""
    data = base64.b64decode(column["f64"], validate=True)
    return [v for (v,) in struct.iter_unpack("<Q", data)]


def test_awkward_doubles_round_trip_bit_for_bit() -> None:
    """Every finite double reads back with its bits, -0.0 and subnormals included."""
    column = encode_column(np.array(AWKWARD))
    assert set(column) == {"f64"}
    assert len(column["f64"]) == 128
    assert _decoded_bits(column) == _bits(AWKWARD)
    assert _bits(column_values(column)) == _bits(AWKWARD)
    # a list encodes as the array does
    assert encode_column(AWKWARD) == column


def test_a_value_which_is_not_finite_is_a_gap() -> None:
    """A gap, NaN or an infinity is written as one NaN and read as NaN."""
    values = [1.0, None, float("nan"), float("inf"), float("-inf"), -0.0]
    column = encode_column(values)
    assert _decoded_bits(column) == [
        _bits([1.0])[0],
        NAN_BITS,
        NAN_BITS,
        NAN_BITS,
        NAN_BITS,
        _bits([-0.0])[0],
    ]
    read = column_values(column)
    assert np.isnan(read[1:5]).all()
    assert plain_spec(column) == [1.0, None, None, None, None, -0.0]
    # bits of another NaN or an infinity read as a gap as well
    odd = struct.pack("<QdQ", 0x7FF0000000000001, float("inf"), 0xFFF8DEADBEEF0000)
    assert np.isnan(column_values({"f64": base64.b64encode(odd).decode()})).all()
    # an array gives its numbers, a gap NaN
    assert _bits(column_values([1.0, None])[:1]) == _bits([1.0])
    assert np.isnan(column_values([1.0, None])[1])


def test_a_column_which_is_no_base64_of_doubles_is_refused() -> None:
    """A text which is no base64 of whole doubles, or another object, is refused."""
    with pytest.raises(ValueError, match="7 bytes"):
        column_values({"f64": base64.b64encode(bytes(7)).decode()})
    with pytest.raises(ValueError, match="no base64"):
        column_values({"f64": "AAAA*AAAAAA="})
    with pytest.raises(ValueError, match="f32"):
        column_values({"f32": "AAAAAAAAAAA="})  # type: ignore[dict-item]
    assert not is_encoded_column({"f64": "", "x": 1})
    assert not is_encoded_column([1.0])


def _chart(points: int) -> Chart:
    """Get a chart of a curve, a band and an area of awkward numbers and gaps."""
    chart = Chart(thinning=None)
    plot = chart.plot()
    x = np.linspace(0.0, 10.0, points)
    y = np.sin(x) / 3.0
    y[points // 3] = np.nan
    y[1] = 5e-324
    y[2] = -0.0
    plot.curve(x, y, yerr=np.abs(y) / 7.0, label="curve")
    plot.band(x, y - 0.1, y + 0.1, median=y, label="band")
    plot.area(x, y, y + 0.2, label="area")
    plot.curve([0.0, 1.0, 2.0], [1.0, None, 1.0 / 3.0], label="short")
    return chart


def test_long_columns_are_encoded_and_read_back_as_the_spec(tmp_path: Path) -> None:
    """The long columns of the JSON are encoded, the short ones arrays, both exact."""
    chart = _chart(500)
    text = chart.to_json()
    spec = json.loads(text)
    curve, band, area, short = spec["plots"][0]["elements"]
    for element, names in (
        (curve, ("x", "y", "yerr")),
        (band, ("x", "low", "high", "median")),
        (area, ("x", "from", "to")),
    ):
        for name in names:
            assert is_encoded_column(element[name]), (element["kind"], name)
    assert short["x"] == [0.0, 1.0, 2.0]
    assert short["y"] == [1.0, None, 1.0 / 3.0]
    # the spec as a dictionary keeps its arrays, which the JSON gives back exactly
    assert isinstance(chart.spec()["plots"][0]["elements"][0]["x"], list)
    assert plain_spec(spec) == chart.spec()
    y = chart.spec()["plots"][0]["elements"][0]["y"]
    assert _bits(column_values(curve["y"])[:3]) == _bits(y[:3])
    # the saved file is the text of `to_json`
    saved = chart.save(tmp_path / "chart.json").read_text(encoding="utf-8")
    assert saved == text


def test_a_column_shorter_than_the_threshold_stays_an_array() -> None:
    """A column of fewer than `DENSE_COLUMN_LENGTH` values is an array of numbers."""
    for points, encoded in (
        (DENSE_COLUMN_LENGTH - 1, False),
        (DENSE_COLUMN_LENGTH, True),
    ):
        chart = Chart(thinning=None)
        chart.plot().curve(np.arange(points, dtype=float), np.ones(points) / 3.0)
        (curve,) = json.loads(chart.to_json())["plots"][0]["elements"]
        assert is_encoded_column(curve["y"]) is encoded


def test_an_encoded_spec_draws_the_bytes_of_its_arrays() -> None:
    """The SVG and the PNG of the encoded JSON are those of the arrays, byte for byte."""
    chart = _chart(500)
    dense = chart.to_json()
    plain = json.dumps(chart.spec(), allow_nan=False)
    assert "f64" in dense and "f64" not in plain
    assert sbmlsim_core.render_svg(dense) == sbmlsim_core.render_svg(plain)
    assert sbmlsim_core.render_png(dense, dpi=96.0) == sbmlsim_core.render_png(
        plain, dpi=96.0
    )
    assert sbmlsim_core.figure_geometry(dense) == sbmlsim_core.figure_geometry(plain)
    assert chart.svg() == sbmlsim_core.render_svg(plain)


def test_a_figure_of_many_draws_is_about_eleven_bytes_per_value() -> None:
    """A figure of 1010 lines of 460k points (#214) holds about 8 * 4 / 3 bytes per value."""
    rng = np.random.default_rng(214)
    chart = Chart(thinning=None)
    plot = chart.plot()
    lines, points = 1010, 455
    # times of a solver, whose decimals are long
    t = np.sort(np.linspace(0.0, 24.0, points) * (1.0 + 1e-3 * rng.random(points)))
    for _ in range(lines):
        plot.curve(t, np.exp(-t / (5.0 + rng.random())) * rng.lognormal())
    dense = len(chart.to_json().encode())
    plain = len(json.dumps(chart.spec(), allow_nan=False, separators=(",", ":")))
    values = 2 * lines * points
    assert values == 919_100
    per_value = dense / values
    print(
        f"\n{lines} lines of {points} points: {plain / 1e6:.1f} MB as decimal arrays, "
        f"{dense / 1e6:.1f} MB encoded, {per_value:.2f} bytes per value"
    )
    # the base64 of 8 bytes per value, plus the fields of every curve
    assert 32 / 3 <= per_value < 32 / 3 + 0.3
    assert dense < plain / 1.5
