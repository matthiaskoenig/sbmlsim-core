"""Tests of the chart builder of the figure contract `figure/1`."""

import base64
import json
import math
import re
import xml.etree.ElementTree as ET
from pathlib import Path
from typing import Any, Literal

import numpy as np
import pytest
import sbmlsim_core
from sbmlsim_core.chart import BAND_OPACITY, Chart, ChartAxis, axis_label

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


def _pint() -> Any:
    """Get pint, which is optional: a test of quantities is skipped without it."""
    return pytest.importorskip("pint")


def _xr() -> Any:
    """Get xarray, which is optional: a test of data arrays is skipped without it."""
    return pytest.importorskip("xarray")


def Q(value: Any, unit: str) -> Any:
    """Get a quantity of the application registry of pint."""
    return _pint().get_application_registry().Quantity(value, unit)


def test_spec_is_figure_1() -> None:
    """A chart of one plot with one curve is a spec of `figure/1`."""
    chart = Chart(400, 300, title="decay")
    plot = chart.plot(x=ChartAxis(label="time"), y=ChartAxis(label="A"))
    element = plot.curve([0, 1, 2], [1.0, 0.5, 0.25], label="A")

    spec = chart.spec()
    assert spec["contract"] == "figure/1"
    assert spec["width"] == 400
    assert spec["height"] == 300
    assert spec["title"] == "decay"
    assert spec["grid"] == {"rows": 1, "columns": 1, "wspace": 0.3, "hspace": 0.3}
    assert len(spec["plots"]) == 1
    p = spec["plots"][0]
    assert (p["row"], p["column"]) == (0, 0)
    assert p["x"]["label"] == "time"
    assert "unit" not in p["x"]
    assert "y2" not in p
    (curve,) = p["elements"]
    assert element == curve["id"] == "e0"
    assert curve["kind"] == "curve"
    assert curve["label"] == "A"
    assert curve["x"] == [0.0, 1.0, 2.0]
    assert curve["y"] == [1.0, 0.5, 0.25]
    assert "xerr" not in curve


def test_nan_is_null() -> None:
    """A NaN or an infinite value is a gap, `null` in the JSON."""
    chart = Chart()
    plot = chart.plot()
    plot.curve([0, 1, 2], [1.0, math.nan, math.inf])

    text = chart.to_json()
    assert "NaN" not in text
    assert "Infinity" not in text
    assert json.loads(text)["plots"][0]["elements"][0]["y"] == [1.0, None, None]


def test_axis_label() -> None:
    """The label of an axis is its name and the short form of its unit."""
    assert axis_label("time", "hr") == "time [h]"
    assert axis_label("time", Q(1, "hr").units) == "time [h]"
    assert axis_label("ratio", "dimensionless") == "ratio"
    assert axis_label("ratio", None) == "ratio"


def test_quantities_set_unit_and_label() -> None:
    """A quantity on an axis without a unit gives the axis its unit."""
    chart = Chart()
    plot = chart.plot(x=ChartAxis(label="time"))
    plot.curve(Q([1, 2], "hr"), [3.0, 4.0])

    x = chart.spec()["plots"][0]["x"]
    assert x["label"] == "time"
    assert x["unit"] == "h"
    assert axis_label(x["label"], x["unit"]) == "time [h]"
    assert "time [h]" in chart.svg()


def test_quantity_converted_to_axis_unit() -> None:
    """A quantity on an axis with a unit is converted to that unit."""
    chart = Chart()
    plot = chart.plot(x=ChartAxis(label="time", unit="hr"), y=ChartAxis(unit="mM"))
    plot.curve(Q([30, 90], "min"), Q([500.0, 1000.0], "µM"))
    plot.curve([1.0, 2.0], [0.1, 0.2])

    spec = chart.spec()["plots"][0]
    first, second = spec["elements"]
    assert first["x"] == [0.5, 1.5]
    assert first["y"] == pytest.approx([0.5, 1.0])
    # plain values on an axis with a unit are in that unit
    assert second["x"] == [1.0, 2.0]
    assert spec["y"]["unit"] == "mM"


def test_quantity_of_another_dimension_refused() -> None:
    """A quantity of a dimension the axis cannot take names the axis."""
    chart = Chart()
    plot = chart.plot(x=ChartAxis(unit="hr"))
    with pytest.raises(_pint().DimensionalityError, match="axis x"):
        plot.curve(Q([1, 2], "mM"), [1.0, 2.0])

    plot = Chart().plot()
    plot.curve([0, 1], Q([1, 2], "mM"))
    with pytest.raises(_pint().DimensionalityError, match="axis y"):
        plot.curve([0, 1], Q([1, 2], "s"))


def test_dataarray_units() -> None:
    """A data array is a quantity of `attrs["units"]`."""
    chart = Chart()
    plot = chart.plot(y=ChartAxis(label="cp", unit="mM"))
    time = _xr().DataArray(np.array([0.0, 60.0]), attrs={"units": "minute"})
    cp = _xr().DataArray(np.array([1.0, 2.0]), attrs={"units": "µM"})
    plain = _xr().DataArray(np.array([3.0, 4.0]))
    plot.curve(time, cp)
    plot.curve(plain, plain)

    spec = chart.spec()["plots"][0]
    assert spec["x"]["unit"] == "min"
    assert spec["elements"][0]["x"] == [0.0, 60.0]
    assert spec["elements"][0]["y"] == pytest.approx([1e-3, 2e-3])
    assert spec["elements"][1]["y"] == [3.0, 4.0]


def test_svg_and_png() -> None:
    """A chart renders as SVG and as PNG."""
    chart = Chart()
    chart.plot(x=ChartAxis(label="x"), y=ChartAxis(label="y")).curve(
        [0, 1, 2], [0, 1, 4], marker="circle"
    )

    root = ET.fromstring(chart.svg())
    assert root.tag.endswith("svg")
    assert chart._repr_svg_() == chart.svg()
    assert chart.png().startswith(PNG_SIGNATURE)
    # the same PNG on any number of threads (since 0.50.0)
    assert chart.png(threads=1) == chart.png(threads=4)
    assert len(chart.png(dpi=72.0)) < len(chart.png(dpi=288.0))


def test_a_png_states_its_resolution() -> None:
    """A PNG carries its dpi, which LaTeX sizes an included image by."""
    import io

    Image = pytest.importorskip("PIL.Image")

    chart = Chart()
    chart.plot().curve([0, 1], [0, 1])
    for dpi in (72.0, 300.0):
        with Image.open(io.BytesIO(chart.png(dpi=dpi))) as image:
            assert image.info["dpi"] == pytest.approx((dpi, dpi), abs=0.1)
    # a resolution the PNG has is replaced, not doubled
    from sbmlsim_core.chart.builder import _with_resolution

    png = _with_resolution(_with_resolution(chart.png(dpi=72.0), 150.0), 300.0)
    assert png.count(b"pHYs") == 1
    with Image.open(io.BytesIO(png)) as image:
        image.load()
        assert image.info["dpi"] == pytest.approx((300, 300), abs=0.1)


def test_save_by_suffix(tmp_path: Path) -> None:
    """A chart is saved as SVG, PNG or JSON by the suffix of its path."""
    chart = Chart()
    chart.plot().curve([0, 1], [0, 1])

    svg = chart.save(tmp_path / "chart.svg")
    assert svg == tmp_path / "chart.svg"
    ET.parse(svg)
    png = chart.save(str(tmp_path / "chart.png"), dpi=72.0)
    assert png.read_bytes().startswith(PNG_SIGNATURE)
    spec = chart.save(tmp_path / "chart.json")
    assert json.loads(spec.read_text(encoding="utf-8")) == chart.spec()
    assert spec.read_text(encoding="utf-8") == chart.to_json()
    with pytest.raises(ValueError, match=r"\.pdf"):
        chart.save(tmp_path / "chart.pdf")


def test_save_many_serializes_once_per_save(tmp_path: Path) -> None:
    from unittest.mock import patch

    chart = Chart()
    plot = chart.plot()
    plot.curve([0, 1], [1, 2])
    svg, png, spec = [tmp_path / f"chart.{suffix}" for suffix in ("SVG", "png", "json")]
    with patch.object(Chart, "to_json", wraps=chart.to_json) as serialize:
        assert chart.save_many([str(svg), png, spec], dpi=90, threads=1) == [
            svg,
            png,
            spec,
        ]
        serialize.assert_called_once_with()
    assert svg.read_text(encoding="utf-8") == chart.svg()
    assert png.read_bytes() == chart.png(dpi=90, threads=1)
    assert spec.read_text(encoding="utf-8") == chart.to_json()
    plot.curve([0, 1], [2, 1])
    chart.save_many([spec, svg])
    assert spec.read_text(encoding="utf-8") == chart.to_json()
    assert svg.read_text(encoding="utf-8") == chart.svg()


def test_save_many_keeps_custom_rendering(tmp_path: Path) -> None:
    class CustomChart(Chart):
        def svg(self) -> str:
            return "<svg/>"

    chart = CustomChart()
    chart.plot().curve([1, 2], [3, 4])
    svg, spec = chart.save_many([tmp_path / "custom.svg", tmp_path / "custom.json"])
    assert svg.read_text(encoding="utf-8") == "<svg/>"
    assert spec.read_text(encoding="utf-8") == chart.to_json()


def test_duplicate_id_refused() -> None:
    """An element id is unique within the chart."""
    chart = Chart(rows=1, columns=2)
    first = chart.plot(0, 0)
    second = chart.plot(0, 1)
    first.curve([0], [0], id="a")
    with pytest.raises(ValueError, match="'a'"):
        second.curve([0], [0], id="a")
    # a default id skips an id which was given
    first.curve([0], [0], id="e1")
    assert first.curve([0], [0]) == "e2"
    assert second.curve([0], [0]) == "e3"


def test_every_kind() -> None:
    """Every kind of element builds and renders."""
    chart = Chart(900, 900, rows=4, columns=4)
    plots = iter(chart.plot(i // 4, i % 4) for i in range(16))

    kinds = {
        "curve": next(plots).curve(
            [0, 1, 2], [1, 2, 3], xerr=[0.1] * 3, yerr=[0.2] * 3, marker="square"
        ),
        "band": next(plots).band([0, 1, 2], [0, 1, 2], [2, 3, 4], median=[1, 2, 3]),
        "area": next(plots).area([0, 1, 2], [0, 0, 0], [1, 2, 1]),
        "bar": next(plots).bar([0, 1], [3, 4], err=[0.5, 0.5], bar_width=0.5),
        "box": next(plots).box(
            [0, 1],
            [
                {"low_whisker": 0, "q1": 1, "median": 2, "q3": 3, "high_whisker": 4},
                {
                    "low_whisker": 1,
                    "q1": 2,
                    "median": 3,
                    "q3": 4,
                    "high_whisker": 5,
                    "outliers": [7.0],
                },
            ],
        ),
        "violin": next(plots).violin(
            [0], [{"values": [0, 1, 2], "density": [0.1, 0.5, 0.1]}]
        ),
        "histogram": next(plots).histogram([0, 1, 2, 3], [1, 4, 2]),
        "heatmap": next(plots).heatmap(
            ["a", "b"], ["c", "d"], [[0, 1], [2, 3]], text=[["0", "1"], ["2", "3"]]
        ),
        "text": next(plots).text(0.5, 0.5, "hello", anchor="middle"),
        "rule": next(plots).rule(1.0, orientation="vertical"),
        "polygon": next(plots).polygon([[[0, 0], [1, 0], [0, 1]]]),
    }
    horizontal = next(plots)
    horizontal.bar([0, 1], Q([1, 2], "hr"), horizontal=True)
    colored = next(plots)
    assert colored.colorbar("magma", 0.0, 1.0, label="value") is None

    spec = chart.spec()
    elements = {e["id"]: e for p in spec["plots"] for e in p["elements"]}
    for kind, element in kinds.items():
        assert elements[element]["kind"] == kind
    assert elements[kinds["area"]]["from"] == [0.0, 0.0, 0.0]
    assert elements[kinds["bar"]]["width"] == 0.5
    assert elements[kinds["heatmap"]]["scale"] == {
        "name": "viridis",
        "low": 0.0,
        "high": 3.0,
        "log": False,
    }
    # a horizontal bar has its heights on the x axis
    assert spec["plots"][11]["x"]["unit"] == "h"
    assert spec["plots"][12]["colorbar"] == {
        "scale": {"name": "magma", "low": 0.0, "high": 1.0, "log": False},
        "label": "value",
    }
    ET.fromstring(chart.svg())


def test_grid_and_spans() -> None:
    """Plots are placed in the grid of the chart with their spans."""
    chart = Chart(rows=2, columns=3, wspace=0.1, hspace=0.2, legend_scope="row")
    chart.plot(0, 0, column_span=3, title="top", legend_order=["b", "a"])
    chart.plot(
        1, 1, row_span=1, column_span=2, y2=ChartAxis(label="right"), legend=False
    ).curve([0, 1], [1, 2], axis="y2", label="r")

    spec = chart.spec()
    assert spec["grid"] == {"rows": 2, "columns": 3, "wspace": 0.1, "hspace": 0.2}
    assert spec["legend"] == {"scope": "row", "position": "inside"}
    top, bottom = spec["plots"]
    assert top["id"] != bottom["id"]
    assert (top["row"], top["column"], top["column_span"]) == (0, 0, 3)
    assert top["title"] == "top"
    assert top["legend_order"] == ["b", "a"]
    assert (bottom["row"], bottom["column"], bottom["column_span"]) == (1, 1, 2)
    assert bottom["y2"]["label"] == "right"
    assert bottom["legend"] is False
    assert bottom["elements"][0]["axis"] == "y2"
    ET.fromstring(chart.svg())


def test_invalid_spec_message() -> None:
    """A spec the renderer refuses raises its `ValueError` with the path."""
    chart = Chart()
    chart.plot().heatmap(["a", "b"], ["c", "d"], [[0, 1]])
    with pytest.raises(ValueError, match=r"plots\[0\]\.elements\[0\]"):
        chart.svg()


def test_dashed_rule() -> None:
    """A rule takes the type and width of its line."""
    chart = Chart()
    chart.plot().rule(1.0, line="dashed", width=1.5, color="#ff0000")

    (rule,) = chart.spec()["plots"][0]["elements"]
    assert rule["style"]["line"] == {"type": "dashed", "width": 1.5}
    assert rule["style"]["color"] == "#ff0000"
    assert "stroke-dasharray" in chart.svg()


def test_band_fill_and_median_style() -> None:
    """A band takes the fill and the line of its median."""
    chart = Chart()
    plot = chart.plot()
    plot.band([0, 1], [0, 1], [2, 3], median=[1, 2], line="dotted", width=1.0)
    plot.band([0, 1], [0, 1], [2, 3], fill="#00ff00")
    plot.band([0, 1], [0, 1], [2, 3], fill_opacity=0.5)

    dotted, colored, translucent = chart.spec()["plots"][0]["elements"]
    assert dotted["style"]["line"] == {"type": "dotted", "width": 1.0}
    assert "fill" not in dotted["style"]
    # a fill color keeps the opacity of a band of the renderer
    assert colored["style"]["fill"] == {"color": "#00ff00", "opacity": BAND_OPACITY}
    assert translucent["style"]["fill"] == {"opacity": 0.5}


def test_bar_outline() -> None:
    """A bar takes the line of its outline and its fill."""
    chart = Chart()
    plot = chart.plot()
    plot.bar([0, 1], [1, 2], line="solid", width=1.0, fill="#ffffff", color="#000000")
    plot.bar([0, 1], [1, 2])

    outlined, plain = chart.spec()["plots"][0]["elements"]
    assert outlined["style"] == {
        "color": "#000000",
        "opacity": 1.0,
        "line": {"type": "solid", "width": 1.0},
        "fill": {"color": "#ffffff", "opacity": 1.0},
    }
    assert plain["style"] == {"opacity": 1.0}


def test_marker_edge_width() -> None:
    """The markers of a curve and of the outliers of a box take an edge width."""
    chart = Chart()
    plot = chart.plot()
    plot.curve([0], [0], marker="circle", marker_edge="#000000", marker_edge_width=0.5)
    stats = {"low_whisker": 0, "q1": 1, "median": 2, "q3": 3, "high_whisker": 4}
    plot.box([0], [stats], marker="x", marker_fill="#ffffff", marker_edge_width=2.0)

    curve, box = chart.spec()["plots"][0]["elements"]
    assert curve["style"]["marker"]["edge_width"] == 0.5
    assert curve["style"]["marker"]["edge"] == "#000000"
    assert box["style"]["marker"]["edge_width"] == 2.0
    assert box["style"]["marker"]["fill"] == "#ffffff"


def test_quantity_polygon() -> None:
    """The coordinates of a polygon are values of the axes."""
    chart = Chart()
    plot = chart.plot(x=ChartAxis(unit="hr"))
    plot.polygon([Q([[0, 0], [60, 0], [0, 60]], "min")])
    # a tuple of three points is three points
    plot.polygon([((0, 0), (2, 0), (0, 30))])

    spec = chart.spec()["plots"][0]
    first, second = spec["elements"]
    assert first["paths"] == [[[0.0, 0.0], [1.0, 0.0], [0.0, 60.0]]]
    assert second["paths"] == [[[0.0, 0.0], [2.0, 0.0], [0.0, 30.0]]]
    assert spec["y"]["unit"] == "min"
    with pytest.raises(_pint().DimensionalityError, match="axis x"):
        chart.plots[0].polygon([Q([[0, 0], [1, 0], [0, 1]], "mM")])
    with pytest.raises(ValueError, match=r"paths\[0\].*\(n, 2\)"):
        chart.plots[0].polygon([[0, 1, 2, 3]])


def test_polygon_of_two_points_refused() -> None:
    """A ring of fewer than 3 points is refused by the renderer."""
    chart = Chart()
    chart.plot().polygon([((0, 0), (1, 1))])
    with pytest.raises(
        ValueError, match=r"paths\[0\]: 2 points, a ring needs at least 3"
    ):
        chart.svg()


def _squares(n: int) -> list[list[np.ndarray]]:
    """The rings of `n` unit squares side by side, a polygon of one ring each."""
    return [
        [np.array([[2 * k, 0], [2 * k + 1, 0], [2 * k + 1, 1], [2 * k, 1]])]
        for k in range(n)
    ]


def test_polygons_are_coloured_by_value() -> None:
    """Polygons take the colours of their values on the scale, a gap `missing`."""
    chart = Chart()
    plot = chart.plot()
    element = plot.polygons(
        _squares(3),
        [0.0, float("nan"), 2.0],
        ids=["z1", "z2", "z3"],
        missing="lightgrey",
        stroke_width=0.6,
        pickable=True,
    )
    plot.colorbar("viridis", 0.0, 2.0, label="ATP")
    written = chart.spec()["plots"][0]["elements"][0]
    assert written["id"] == element
    assert written["kind"] == "polygons"
    assert written["polygon_ids"] == ["z1", "z2", "z3"]
    assert written["values"] == [0.0, None, 2.0]
    assert written["scale"] == {
        "name": "viridis",
        "low": 0.0,
        "high": 2.0,
        "log": False,
    }
    assert written["missing"] == "#d3d3d3"
    assert written["stroke_width"] == 0.6
    assert written["pickable"] is True
    assert written["rings"][0] == [[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]]

    root = ET.fromstring(chart.svg())
    paths = [
        node
        for node in root.iter("{http://www.w3.org/2000/svg}path")
        if node.get("data-polygon") is not None
    ]
    fills = [path.get("fill") for path in paths]
    expected = sbmlsim_core.color_scale("viridis", 0.0, 2.0, [0.0, 2.0])
    assert fills == [expected[0], "#d3d3d3", expected[1]]
    assert [path.get("data-polygon") for path in paths] == ["z1", "z2", "z3"]


def test_polygons_of_one_value_take_the_middle_colour() -> None:
    """A readout which is the same everywhere is a scale of one value, no error."""
    chart = Chart()
    plot = chart.plot()
    plot.polygons(_squares(2), [3.0, 3.0], ids=["a", "b"], end=0.8)
    plot.colorbar("viridis", 3.0, 3.0, end=0.8)
    scale = chart.spec()["plots"][0]["elements"][0]["scale"]
    assert (scale["low"], scale["high"], scale["end"]) == (3.0, 3.0, 0.8)
    middle = sbmlsim_core.color_scale("viridis", 0.0, 1.0, [0.4])[0]
    root = ET.fromstring(chart.svg())
    fills = {
        node.get("fill")
        for node in root.iter("{http://www.w3.org/2000/svg}path")
        if node.get("data-polygon") is not None
    }
    assert fills == {middle}


def test_polygons_need_an_id_and_a_value_per_polygon() -> None:
    """The ids and the values are one per polygon, the colours are colours."""
    plot = Chart().plot()
    with pytest.raises(ValueError, match="1 ids for 2 polygons"):
        plot.polygons(_squares(2), [1.0, 2.0], ids=["a"])
    with pytest.raises(ValueError, match="3 values for 2 polygons"):
        plot.polygons(_squares(2), [1.0, 2.0, 3.0], ids=["a", "b"])
    with pytest.raises(ValueError, match="stroke color"):
        plot.polygons(_squares(1), [1.0], ids=["a"], stroke="none")


def test_categories() -> None:
    """Names on a category axis are the indices of their categories."""
    chart = Chart()
    given = chart.plot(x=ChartAxis(scale="category", categories=["a", "b", "c"]))
    given.bar(["c", "a"], [1, 2])
    given.text("b", 1.0, "middle")
    with pytest.raises(ValueError, match=r"'d'.*axis x"):
        given.bar(["d"], [1])

    collected = chart.plot(x=ChartAxis(scale="category"))
    collected.box(["x", "y"], [_box(), _box()])
    collected.violin(["y", "z"], [_violin(), _violin()])
    collected.curve(["z", "x"], [1, 2])

    numeric = chart.plot()
    with pytest.raises(ValueError, match="no category axis"):
        numeric.bar(["a"], [1])

    first, second, third = chart.spec()["plots"]
    assert first["x"]["categories"] == ["a", "b", "c"]
    assert first["elements"][0]["x"] == [2.0, 0.0]
    assert first["elements"][1]["x"] == 1.0
    assert second["x"]["categories"] == ["x", "y", "z"]
    assert second["elements"][0]["positions"] == [0.0, 1.0]
    assert second["elements"][1]["positions"] == [1.0, 2.0]
    assert second["elements"][2]["x"] == [2.0, 0.0]
    assert "categories" not in third["x"]


def _box() -> dict[str, float]:
    return {"low_whisker": 0, "q1": 1, "median": 2, "q3": 3, "high_whisker": 4}


def _violin() -> dict[str, list[float]]:
    return {"values": [0, 1, 2], "density": [0.1, 0.5, 0.1]}


def test_not_finite_positions_refused() -> None:
    """A statistic of a box, a text and a rule must be finite numbers."""
    plot = Chart().plot()
    with pytest.raises(ValueError, match=r"stats\[0\]\.median"):
        plot.box([0], [{**_box(), "median": math.nan}])
    with pytest.raises(ValueError, match="x of a text"):
        plot.text(math.inf, 0, "t")
    with pytest.raises(ValueError, match="value of a rule"):
        plot.rule(math.nan)
    # an outlier which is not finite is left out
    plot.box([0], [{**_box(), "outliers": [7.0, math.nan]}])
    assert plot.spec()["elements"][0]["stats"][0]["outliers"] == [7.0]


def test_numpy_scalars_serialize() -> None:
    """Numbers of numpy are written as numbers of JSON."""
    # numpy scalars where the signatures say int and float, as callers pass them
    sizes: dict[str, Any] = {"width": np.float64(400), "height": np.int64(300)}
    grid: dict[str, Any] = {
        "rows": np.int64(1),
        "columns": np.int64(1),
        "wspace": np.float32(0.1),
    }
    chart = Chart(**sizes, **grid, fonts={"tick": np.float64(9)})
    cell: dict[str, Any] = {
        "row": np.int64(0),
        "column": np.int64(0),
        "row_span": np.int64(1),
    }
    chart.plot(**cell).curve([0], [0])
    spec = json.loads(chart.to_json())
    assert spec["fonts"] == {"tick": 9.0}
    assert spec["plots"][0]["row_span"] == 1


def test_frame_and_declared_legends() -> None:
    """An axis takes a frame and a plot its declared legends."""
    chart = Chart()
    chart.plot(y=ChartAxis(frame=(0, 10)), declared_legends=[["a"], ["a", "b"]]).curve(
        [0], [0]
    )

    plot = chart.spec()["plots"][0]
    assert plot["y"]["frame"] == {"low": 0.0, "high": 10.0}
    assert plot["declared_legends"] == [["a"], ["a", "b"]]


def test_dataarray_name_labels_axis() -> None:
    """A data array names an axis without a label."""
    chart = Chart()
    plot = chart.plot(y=ChartAxis(label="given"))
    time = _xr().DataArray(np.array([0.0, 1.0]), name="time", attrs={"units": "hr"})
    cp = _xr().DataArray(np.array([1.0, 2.0]), name="cp")
    plot.curve(time, cp)

    spec = chart.spec()["plots"][0]
    assert spec["x"]["label"] == "time"
    assert spec["y"]["label"] == "given"


def test_bad_units_name_the_axis() -> None:
    """Units which cannot be read or converted name the axis."""
    # a unit of a data array is read only when it is converted
    plot = Chart().plot(x=ChartAxis(unit="hr"))
    bad = _xr().DataArray(np.array([1.0]), attrs={"units": "no_such_unit"})
    with pytest.raises(ValueError, match="axis x"):
        plot.curve(bad, [1.0])
    plot = Chart().plot()
    plot.curve(bad, [1.0])
    assert plot.spec()["x"]["unit"] == "no_such_unit"

    # a quantity of another registry is converted by its own registry
    registry = _pint().UnitRegistry()
    plot = Chart().plot(x=ChartAxis(unit="hr"))
    plot.curve(registry.Quantity([60.0], "min"), [1.0])
    assert plot.spec()["elements"][0]["x"] == [1.0]
    with pytest.raises(_pint().DimensionalityError, match="axis x"):
        plot.curve(registry.Quantity([1.0], "mM"), [1.0])

    # an axis unit the registry does not know is shown as given and takes no
    # quantity
    plot = Chart().plot(x=ChartAxis(unit="IU_insulin/ml"))
    assert plot.spec()["x"]["unit"] == "IU_insulin/ml"
    with pytest.raises(ValueError, match="axis x"):
        plot.curve(Q([1.0], "mg/ml"), [1.0])


def test_spec_is_a_copy() -> None:
    """Changing a spec does not change the chart."""
    chart = Chart()
    chart.plot().curve([0, 1], [0, 1])
    spec = chart.spec()
    spec["plots"][0]["elements"][0]["y"][0] = 5.0
    assert chart.spec()["plots"][0]["elements"][0]["y"][0] == 0.0


def test_colour_names_are_normalized_and_alpha_is_an_opacity() -> None:
    """Names of matplotlib reach the spec as `#rrggbb`, an alpha multiplies opacity."""
    chart = Chart()
    plot = chart.plot()
    plot.curve(
        [0, 1],
        [0, 1],
        color="#ff000080",
        marker="circle",
        marker_fill="none",
        marker_edge="tab:red",
        opacity=0.5,
    )
    plot.curve([0, 1], [0, 1], color="C0")
    plot.curve([0, 1], [0, 1], color="black")
    plot.band([0, 1], [0, 0], [1, 1], fill="tab:red", fill_opacity=0.5)
    styles = [e["style"] for e in chart.spec()["plots"][0]["elements"]]
    assert styles[0]["color"] == "#ff0000"
    assert styles[0]["opacity"] == pytest.approx(0.5 * 128 / 255)
    assert styles[0]["marker"]["fill"] == "none"
    assert styles[0]["marker"]["edge"] == "#d62728"
    assert styles[1]["color"] == "#1f77b4"
    assert styles[2]["color"] == "#000000"
    assert styles[3]["fill"] == {"color": "#d62728", "opacity": 0.5}


def test_colorbar_part_ticks_and_labels() -> None:
    """A color bar takes the part of the map, its ticks and their labels."""
    chart = Chart()
    plot = chart.plot()
    plot.colorbar(
        "viridis",
        10.0,
        120.0,
        label="dose [mg]",
        start=0.0,
        end=0.85,
        ticks=[10.0, 60.0, 120.0],
        tick_labels=["10", "60", "120"],
    )

    bar = chart.spec()["plots"][0]["colorbar"]
    assert bar == {
        "scale": {
            "name": "viridis",
            "low": 10.0,
            "high": 120.0,
            "log": False,
            "end": 0.85,
        },
        "label": "dose [mg]",
        "ticks": [10.0, 60.0, 120.0],
        "tick_labels": ["10", "60", "120"],
    }
    assert "colorbars" not in chart.spec()["plots"][0]
    chart.svg()


def test_categorical_colorbar() -> None:
    """A categorical color bar has one band per integer and its labels."""
    chart = Chart()
    plot = chart.plot()
    plot.colorbar(
        "viridis", 0, 2, end=0.85, tick_labels=["a", "b", "c"], categorical=True
    )

    bar = chart.spec()["plots"][0]["colorbar"]
    assert bar["categorical"] is True
    assert bar["tick_labels"] == ["a", "b", "c"]
    assert "ticks" not in bar
    svg = chart.svg()
    assert svg.count(">b<") == 1


def test_several_colorbars_stack() -> None:
    """Every call of `colorbar` adds a color bar, which the renderer stacks.

    One bar is the field `colorbar` of the plot, several are `colorbars`.
    """
    chart = Chart()
    plot = chart.plot()
    plot.colorbar("viridis", 0.0, 1.0, label="first")
    plot.colorbar("magma", 1.0, 100.0, label="second", log=True)

    spec = chart.spec()["plots"][0]
    assert "colorbar" not in spec
    bars = spec["colorbars"]
    assert [b["label"] for b in bars] == ["first", "second"]
    svg = chart.svg()
    assert '-p0-colorbar"' in svg
    assert '-p0-colorbar-1"' in svg


def test_tick_marks_visible() -> None:
    """An axis shows its tick marks independent of its labels."""
    chart = Chart()
    plot = chart.plot(x=ChartAxis(ticks_visible=False, tick_marks_visible=True))
    plot.curve([0, 1], [0, 1])

    spec = chart.spec()["plots"][0]
    assert spec["x"]["ticks_visible"] is False
    assert spec["x"]["tick_marks_visible"] is True
    assert "tick_marks_visible" not in spec["y"]


def test_font_weights_and_tick_y() -> None:
    """The fonts take the weights of the texts and the size of the y tick labels."""
    chart = Chart(fonts={"tick": 10, "tick_y": 12, "label_weight": "bold"})
    chart.plot().curve([0, 1], [0, 1])

    assert chart.spec()["fonts"] == {
        "tick": 10.0,
        "tick_y": 12.0,
        "label_weight": "bold",
    }
    chart.svg()


def test_legend_swatches() -> None:
    """A legend group is shown with the style of its swatch."""
    chart = Chart()
    plot = chart.plot(legend_swatches={"scan": {"color": "#21918c", "line": "dashed"}})
    plot.curve([0, 1], [0, 1], color="#440154", label="scan", legend="scan")
    plot.curve([0, 1], [1, 2], color="#fde725", legend="scan")

    spec = chart.spec()["plots"][0]
    assert spec["legend_swatches"] == {
        "scan": {
            "color": "#21918c",
            "opacity": 1.0,
            "line": {"type": "dashed", "width": 2.0},
        }
    }
    assert "#21918c" in chart.svg()


def test_hollow_marker() -> None:
    """A marker fill `none` is a hollow marker."""
    chart = Chart()
    plot = chart.plot()
    plot.curve([0], [0], marker="circle", marker_fill="none", color="#ff0000")

    (curve,) = chart.spec()["plots"][0]["elements"]
    assert curve["style"]["marker"]["fill"] == "none"
    chart.svg()


def test_bar_outline_is_drawn() -> None:
    """The renderer draws the outline of a bar which has a line."""
    chart = Chart()
    plot = chart.plot()
    plot.bar([0], [1], line="solid", width=1.5, color="#123456", fill="#ffffff")

    assert 'stroke="#123456"' in chart.svg()


def test_hidden_axis_lines_and_equal_aspect() -> None:
    """A lobule on a plot without axes: no axis lines, a regular hexagon."""
    hidden = ChartAxis(label_visible=False, ticks_visible=False, line_visible=False)
    chart = Chart(width=300, height=200)
    plot = chart.plot(x=hidden, y=hidden, aspect="equal", legend=False)
    angles = np.linspace(0, 2 * np.pi, 7)[:-1]
    plot.polygon([np.column_stack([np.cos(angles), np.sin(angles)])], line="none")

    spec = chart.spec()["plots"][0]
    assert spec["aspect"] == "equal"
    assert spec["x"]["line_visible"] is False
    assert "line_visible" not in Chart().plot().spec()["x"]
    assert "aspect" not in Chart().plot().spec()
    assert "charton-axis-line" not in chart.svg()

    (panel,) = sbmlsim_core.figure_geometry(chart.to_json())["plots"]
    per_x = panel["rect"]["width"] / (panel["x"]["high"] - panel["x"]["low"])
    per_y = panel["rect"]["height"] / (panel["y"]["high"] - panel["y"]["low"])
    assert per_y == pytest.approx(per_x)


@pytest.mark.parametrize("aspect", ["auto", 0, -1.0, math.inf])
def test_aspect_refused(aspect: Any) -> None:
    """An aspect is `equal` or a positive number."""
    with pytest.raises(ValueError, match="aspect"):
        Chart().plot(aspect=aspect)


def test_error_caps() -> None:
    """The error bars of curves and bars take caps of a length in pixels."""
    chart = Chart()
    plot = chart.plot()
    plot.curve([1, 2], [1, 2], yerr=[0.1, 0.2], error_cap=6, marker="circle")
    plot.bar([1, 2], [1, 2], err=[0.3, 0.3], error_cap=8)
    plot.curve([1, 2], [2, 3], yerr=[0.1, 0.1])

    capped, bars, plain = chart.spec()["plots"][0]["elements"]
    assert (capped["error_cap"], bars["error_cap"]) == (6.0, 8.0)
    assert "error_cap" not in plain
    chart.svg()
    with pytest.raises(ValueError, match="caps"):
        plot.curve([1], [1], yerr=[0.1], error_cap=-1)


def test_heatmap_over_edges() -> None:
    """A heat map over the edges of its cells keeps a numeric axis in its unit."""
    time = ChartAxis(label="time", unit="hr")
    chart = Chart(rows=2)
    heat = chart.plot(0, 0, x=time, y=ChartAxis(label="position"))
    heat.heatmap(
        None,
        None,
        [[1, 2, 3], [4, 5, 6]],
        x_edges=Q([0, 60, 180, 600], "min"),
        y_edges=[0, 0.5, 1],
        scale="PuRd",
    )
    chart.plot(1, 0, x=time).curve(Q([0, 5, 10], "hr"), [0, 1, 0])

    (cells,) = chart.spec()["plots"][0]["elements"]
    assert cells["x_edges"] == [0.0, 1.0, 3.0, 10.0]
    assert cells["y_edges"] == [0.0, 0.5, 1.0]
    assert "rows" not in cells and "columns" not in cells
    # the name of matplotlib is the name of the spec in lower case
    assert cells["scale"]["name"] == "purd"

    above, below = sbmlsim_core.figure_geometry(chart.to_json())["plots"]
    assert above["x"]["kind"] == "linear"
    assert (above["x"]["low"], above["x"]["high"]) == (0.0, 10.0)
    assert above["rect"]["x"] == below["rect"]["x"]
    with pytest.raises(ValueError, match="names or the edges of its rows"):
        heat.heatmap(None, ["a"], [[1]])


def test_heatmap_of_circles() -> None:
    """A heat map of circles draws a disc per cell, whose area is its magnitude."""
    chart = Chart()
    plot = chart.plot()
    plot.heatmap(
        ["a", "b"],
        ["a", "b"],
        [[1.0, -0.25], [-0.25, 1.0]],
        scale="coolwarm",
        low=-1,
        high=1,
        center=0,
        cells="circle",
    )
    (circles,) = chart.spec()["plots"][0]["elements"]
    assert circles["cells"] == "circle"
    assert chart.svg().count("<circle") == 4

    squares = Chart()
    squares.plot().heatmap(["c"], ["d"], [[1.0]])
    assert "cells" not in squares.spec()["plots"][0]["elements"][0]
    assert "<circle" not in squares.svg()


def test_text_size_weight_and_spaces() -> None:
    """A text has a size and a weight of its own and keeps its runs of spaces."""
    chart = Chart()
    plot = chart.plot()
    plot.text(0, 1, "A  Circuit", size=16, weight="bold")
    plot.text(0, 0, "plain")

    heading, plain = chart.spec()["plots"][0]["elements"]
    assert (heading["size"], heading["weight"]) == (16.0, "bold")
    assert "size" not in plain and "weight" not in plain
    svg = chart.svg()
    assert 'font-size="16"' in svg and 'font-weight="bold"' in svg
    assert "A  Circuit" in svg


@pytest.mark.parametrize("name", ["Blues", "Reds", "PuRd", "YlOrRd", "Greys_r"])
def test_color_maps_of_matplotlib(name: str) -> None:
    """A color bar takes a sequential map of matplotlib with its colours."""
    chart = Chart()
    plot = chart.plot()
    plot.curve([0, 1], [0, 1])
    plot.colorbar(name, 0, 1)

    bar = chart.spec()["plots"][0]["colorbar"]
    assert bar["scale"]["name"] == name.lower()
    chart.svg()


def test_wide_grid_fits() -> None:
    """A grid of many thin columns fits its chart when its plots span them."""
    chart = Chart(width=1225, height=300, columns=32, wspace=1.2)
    for k in range(4):
        chart.plot(0, 8 * k, column_span=8).curve([0, 1], [0, 1])

    geometry = sbmlsim_core.figure_geometry(chart.to_json())
    assert geometry["width"] == 1225
    last = geometry["plots"][-1]["rect"]
    assert last["x"] + last["width"] < 1225


def test_legend_locations() -> None:
    """The locations of matplotlib go into the spec, of the chart and of a plot."""
    chart = Chart(400, 300, columns=2, legend_loc="upper left")
    chart.plot(0, 0).curve([0, 1], [0, 1], label="a")
    chart.plot(0, 1, legend_loc="lower_center").curve([0, 1], [0, 1], label="b")
    spec = chart.spec()
    assert spec["legend"]["loc"] == "upper_left"
    assert "legend_loc" not in spec["plots"][0]
    assert spec["plots"][1]["legend_loc"] == "lower_center"
    # best, the default, is no part of the spec, which the renderer of 0.29 reads
    assert "loc" not in Chart(400, 300).spec()["legend"]
    with pytest.raises(ValueError, match="none of best"):
        Chart(400, 300, legend_loc="top")
    with pytest.raises(ValueError, match="none of best"):
        Chart(400, 300).plot(legend_loc="somewhere")


def test_axis_ticks_and_tick_labels() -> None:
    """An axis takes the values of its ticks and their labels (sbmlsim-core#115)."""
    hours = ChartAxis(label="time", unit="hr", ticks=range(0, 145, 24))
    chart = Chart()
    plot = chart.plot(x=hours, y=ChartAxis(ticks=[0, 1], tick_labels=["0\nlow", "1"]))
    plot.curve([0, 144], [0, 1])

    spec = chart.spec()["plots"][0]
    assert spec["x"]["ticks"] == [0, 24, 48, 72, 96, 120, 144]
    assert "tick_labels" not in spec["x"]
    assert spec["y"]["tick_labels"] == ["0\nlow", "1"]
    # an axis without them writes neither, which the renderer of 0.30 reads
    assert "ticks" not in Chart().plot().spec()["x"]
    with pytest.raises(ValueError, match="need its ticks"):
        ChartAxis(tick_labels=["a"])
    with pytest.raises(ValueError, match="as many tick labels"):
        ChartAxis(ticks=[0, 1], tick_labels=["a"])
    with pytest.raises(ValueError, match="category axis"):
        ChartAxis(scale="category", ticks=[0])


def test_color_scale_of_stops() -> None:
    """A scale is a name or the colours of a map at positions."""
    stops = [(0.0, "#006d77"), (0.3, "seagreen"), (1.0, "#d8f3dc")]
    chart = Chart()
    plot = chart.plot()
    plot.heatmap(["r"], ["a", "b"], [[0.0, 1.0]], scale=stops)
    plot.colorbar(stops, 0.1, 2.0, log=True)

    spec = chart.spec()["plots"][0]
    scale = spec["elements"][0]["scale"]
    assert "name" not in scale
    assert scale["stops"] == [[0.0, "#006d77"], [0.3, "#2e8b57"], [1.0, "#d8f3dc"]]
    assert spec["colorbar"]["scale"]["stops"] == scale["stops"]
    chart.svg()
    with pytest.raises(ValueError, match="unknown colour"):
        Chart().plot().colorbar([(0.0, "nocolour"), (1.0, "#ffffff")], 0, 1)
    with pytest.raises(ValueError, match="pair"):
        Chart().plot().colorbar([0.0, 1.0], 0, 1)  # ty: ignore[invalid-argument-type]


def test_colorbar_marks_and_placements() -> None:
    """A color bar takes marks, a placement, a location, a length and a thickness."""
    chart = Chart(800, 400, columns=2)
    first = chart.plot(0, 0)
    first.curve([0, 1], [0, 1])
    first.colorbar(
        "greens_r",
        0.1,
        2.0,
        log=True,
        label="renal function [-]",
        ticks=[0.1, 1, 2],
        tick_labels=["0.1\nsevere", "1", "2"],
        marks=[1.0, {"value": 2.0, "color": "red", "width": 4}],
        placement="top",
        length=0.4,
        thickness=16,
    )
    second = chart.plot(0, 1)
    second.curve([0, 1], [0, 1], label="a")
    second.colorbar("viridis", 0, 1, placement="inset", loc="lower left")

    top = chart.spec()["plots"][0]["colorbar"]
    assert top["marks"] == [
        {"value": 1.0},
        {"value": 2.0, "color": "#ff0000", "width": 4.0},
    ]
    assert (top["placement"], top["length"], top["thickness"]) == ("top", 0.4, 16.0)
    assert "loc" not in top
    inset = chart.spec()["plots"][1]["colorbar"]
    assert (inset["placement"], inset["loc"]) == ("inset", "lower_left")
    svg = chart.svg()
    assert "sbmlsim-colorbar-top" in svg
    assert "sbmlsim-colorbar-inset" in svg
    # a bar right of its panel writes none of the fields
    plain = Chart().plot()
    plain.colorbar("viridis", 0, 1)
    assert set(plain.spec()["colorbar"]) == {"scale"}
    with pytest.raises(ValueError, match="inset bar"):
        Chart().plot().colorbar("viridis", 0, 1, loc="upper left")
    with pytest.raises(ValueError, match="inset bar"):
        Chart().plot().colorbar("viridis", 0, 1, placement="inset", loc="best")
    with pytest.raises(ValueError, match="share above 0"):
        Chart().plot().colorbar("viridis", 0, 1, length=1.5)
    with pytest.raises(ValueError, match="'inset', 'strip' or 'panel'"):
        Chart().plot().colorbar("viridis", 0, 1, placement="left")  # ty: ignore[invalid-argument-type]
    with pytest.raises(ValueError, match="mark of a color bar"):
        Chart().plot().colorbar("viridis", 0, 1, marks=[{"at": 1}])


@pytest.mark.parametrize(
    "marker",
    [
        "triangle_down",
        "triangle_left",
        "triangle_right",
        "star",
        "x_filled",
        "plus_filled",
        "pentagon",
        "hexagon",
        "thin_diamond",
        "octagon",
        "tri_down",
        "tri_up",
        "tri_left",
        "tri_right",
    ],
)
def test_markers_of_matplotlib(marker: str) -> None:
    """The markers of matplotlib, half filled with the colour and their other fill."""
    chart = Chart()
    plot = chart.plot()
    plot.curve(
        [0, 1],
        [0, 1],
        marker=marker,
        size=10,
        marker_fill_style="left",
        marker_fill_alt="white",
    )
    style = chart.spec()["plots"][0]["elements"][0]["style"]["marker"]
    assert style["type"] == marker
    assert (style["fill_style"], style["fill_alt"]) == ("left", "#ffffff")
    chart.svg()
    # a full marker writes neither field
    full = Chart()
    full.plot().curve([0, 1], [0, 1], marker=marker)
    marker_spec = full.spec()["plots"][0]["elements"][0]["style"]["marker"]
    assert "fill_style" not in marker_spec
    assert "fill_alt" not in marker_spec


def test_box_and_error_widths() -> None:
    """A box takes its width, the error bars of a curve and of bars theirs."""
    chart = Chart()
    plot = chart.plot(x=ChartAxis(scale="category", categories=["a", "b"]))
    stats = [{"low_whisker": 0, "q1": 1, "median": 2, "q3": 3, "high_whisker": 4}]
    plot.box([-0.2], stats, box_width=0.35)
    plot.curve([0, 1], [1, 2], yerr=[0.5, 0.5], error_width=2)
    plot.bar([0, 1], [1, 2], err=[0.1, 0.1], error_width=1.5, error_color="white")

    box, curve, bar = chart.spec()["plots"][0]["elements"]
    assert box["width"] == 0.35
    assert curve["error_width"] == 2.0
    assert bar["error_width"] == 1.5
    assert bar["error_color"] == "#ffffff"
    chart.svg()
    plain = Chart()
    plain.plot().curve([0, 1], [1, 2], yerr=[0.5, 0.5])
    assert "error_width" not in plain.spec()["plots"][0]["elements"][0]
    with pytest.raises(ValueError, match="positive number"):
        Chart().plot().box([0], stats, box_width=0)
    with pytest.raises(ValueError, match="width in pixels"):
        Chart().plot().curve([0], [0], yerr=[1], error_width=-1)


def test_legend_below_the_grid_and_titles() -> None:
    """A legend below the grid in columns with a title, a plot legend with its title."""
    chart = Chart(
        600,
        300,
        columns=2,
        legend_position="bottom",
        legend_columns=2,
        legend_title="scan",
        fonts={"plot_title": 14},
    )
    for k in range(2):
        plot = chart.plot(0, k, title=f"p{k}")
        for f in (0.5, 1.0, 2.0):
            plot.curve([0, 1], [0, f], label=f"{f:g}", legend=f"g{f:g}")
    spec = chart.spec()
    assert spec["legend"] == {
        "scope": "plot",
        "position": "bottom",
        "columns": 2,
        "title": "scan",
    }
    assert spec["fonts"]["plot_title"] == 14.0
    geometry = sbmlsim_core.figure_geometry(chart.to_json())
    assert {e["owner"] for e in geometry["legend_entries"]} == {"figure"}
    assert geometry["height"] > 300
    titled = Chart()
    titled.plot(legend_title="3 day").curve([0, 1], [0, 1], label="a")
    assert titled.spec()["plots"][0]["legend_title"] == "3 day"
    assert "sbmlsim-legend-title" in titled.svg()
    assert "columns" not in Chart().spec()["legend"]
    with pytest.raises(ValueError, match="at least 1 column"):
        Chart(legend_columns=0)


def test_legend_columns_and_monospace_text() -> None:
    """A legend of a plot fills its columns, a text takes a monospace font."""
    chart = Chart(columns=2)
    plot = chart.plot(0, 0, legend_columns=2)
    for k in range(4):
        plot.curve([0, 1], [k, k], label=f"study {k}")
    table = chart.plot(0, 1, legend=False)
    table.text(0.1, 0.5, "AUC  mg\u22c5hr/l  12.4", family="monospace")

    spec = chart.spec()
    assert spec["plots"][0]["legend_columns"] == 2
    assert "legend_columns" not in spec["plots"][1]
    (text,) = spec["plots"][1]["elements"]
    assert text["family"] == "monospace"
    geometry = sbmlsim_core.figure_geometry(chart.to_json())
    xs = sorted({e["rect"]["x"] for e in geometry["legend_entries"]})
    assert len(xs) == 2
    assert "ui-monospace" in chart.svg()
    plain = Chart()
    plain.plot().text(0, 0, "x")
    assert "family" not in plain.spec()["plots"][0]["elements"][0]
    with pytest.raises(ValueError, match="at least 1 column"):
        Chart().plot(legend_columns=0)
    with pytest.raises(ValueError, match="'sans' or 'monospace'"):
        Chart().plot().text(0, 0, "x", family="serif")  # ty: ignore[invalid-argument-type]


def test_errors_of_two_sides() -> None:
    """Errors of two sides are a mapping or a tuple, a gap a side not drawn."""
    chart = Chart()
    plot = chart.plot(x=ChartAxis(scale="category", categories=["a", "b"]))
    plot.curve([0, 1, 2], [1, 2, 3], yerr=([math.nan, 0.5, 0.0], [0.3, math.nan, 0.4]))
    plot.curve([0, 1], [1, 2], xerr={"low": [0.1, 0.2], "high": [0.2, 0.1]})
    plot.curve([0, 1], [1, 2], yerr=[0.1, 0.2])
    plot.bar(["a", "b"], [1, 2], err=({"low": [0.1, 0.1], "high": [0.2, 0.2]}))
    elements = chart.spec()["plots"][0]["elements"]
    assert elements[0]["yerr"] == {"low": [None, 0.5, 0.0], "high": [0.3, None, 0.4]}
    assert elements[1]["xerr"] == {"low": [0.1, 0.2], "high": [0.2, 0.1]}
    assert elements[2]["yerr"] == [0.1, 0.2]
    assert elements[3]["err"] == {"low": [0.1, 0.1], "high": [0.2, 0.2]}
    chart.svg()
    with pytest.raises(ValueError, match="'low' and 'high'"):
        Chart().plot().curve([0], [1], yerr={"low": [1]})


def test_contours_and_power_scales() -> None:
    """Contour lines with their labels, filled bands, a power scale and its bar."""
    x = np.linspace(-2, 2, 9)
    y = np.linspace(-1, 1, 5)
    values = np.exp(-np.add.outer(y**2, x**2))
    chart = Chart(columns=2)
    lines = chart.plot(0, 0)
    lines.contour(x, y, values, [0.2, 0.5, 0.8], scale="viridis", labels=True)
    bands = chart.plot(0, 1)
    bands.contour(x, y, values, [0.0, 0.5, 1.0], filled=True, scale="rdbu_r", gamma=2)
    bands.colorbar("rdbu_r", 0.0, 1.0, gamma=2, extend="both")
    spec = chart.spec()
    (contour,) = spec["plots"][0]["elements"]
    assert contour["labels"] == ["0.2", "0.5", "0.8"]
    assert contour["scale"]["low"] == 0.2
    assert len(contour["values"]) == 5
    assert len(contour["values"][0]) == 9
    (filled,) = spec["plots"][1]["elements"]
    assert filled["filled"] is True
    assert filled["scale"]["gamma"] == 2.0
    bar = spec["plots"][1]["colorbar"]
    assert (bar["scale"]["gamma"], bar["extend"]) == (2.0, "both")
    svg = chart.svg()
    assert "sbmlsim-contour-label" in svg
    assert "sbmlsim-contour-band" in svg
    with pytest.raises(ValueError, match="no labels"):
        Chart().plot().contour(x, y, values, [0, 1], filled=True, labels=True)


def test_insets_frames_and_top_axes() -> None:
    """An inset in its host, a frame, coloured tick labels and a top axis."""
    chart = Chart()
    host = chart.plot(
        frame_color="tab:red",
        frame_width=3,
        x=ChartAxis(ticks=[0, 1], tick_label_color=["red", "blue"]),
        x2=ChartAxis(ticks=[0.5], tick_labels=["middle"], label="class"),
    )
    host.curve([0, 1], [0, 1])
    inset = chart.plot(inset=(host, (0.6, 0.6, 0.3, 0.3)), legend=False)
    inset.curve([0, 1], [1, 0])
    spec = chart.spec()
    p, q = spec["plots"]
    assert p["frame"] == {"color": "#d62728", "width": 3.0}
    assert p["x"]["tick_label_color"] == ["#ff0000", "#0000ff"]
    assert p["x2"]["tick_labels"] == ["middle"]
    assert q["inset"] == {"plot": "p0", "x": 0.6, "y": 0.6, "width": 0.3, "height": 0.3}
    assert (q["row"], q["column"]) == (0, 0)
    geometry = sbmlsim_core.figure_geometry(chart.to_json())
    a, b = (plot["rect"] for plot in geometry["plots"])
    assert b["x"] > a["x"] + 0.5 * a["width"]
    svg = chart.svg()
    assert "sbmlsim-frame" in svg
    assert 'data-axis="x2"' in svg
    with pytest.raises(ValueError, match="as many tick label colors"):
        ChartAxis(ticks=[0, 1], tick_label_color=["red"])
    with pytest.raises(ValueError, match="host of an inset"):
        chart.plot(inset=(Chart().plot(), (0, 0, 1, 1)))


def test_texts_arrows_and_unclipped_marks() -> None:
    """Rotated, boxed and anchored texts, arrows and marks in fractions."""
    chart = Chart()
    plot = chart.plot(x=ChartAxis(min=0, max=4), y=ChartAxis(min=0, max=4))
    plot.text(1, 1, "C_{max}", rotation=90, baseline="bottom", box={"fill": "wheat"})
    plot.text(None, None, "anchored", loc="upper left")
    plot.text(1.02, 0.5, "outside", coordinates="axes", clip=False)
    plot.arrow(3, 3, 2, 1, text="note", head="open")
    plot.arrow(3.5, 1.5, 2.8, 0.3, body=1, shrink=0.05)
    plot.curve([-0.02, 0.02], [-0.02, 0.02], coordinates="axes", clip=False)
    plot.polygon([[(0, 0), (0.1, 0), (0.1, 0.1)]], coordinates="axes")
    elements = chart.spec()["plots"][0]["elements"]
    rotated, anchored, outside, note, body, slash, polygon = elements
    assert rotated["rotation"] == 90.0
    assert rotated["baseline"] == "bottom"
    assert rotated["box"] == {"fill": "#f5deb3"}
    assert anchored["loc"] == "upper_left"
    assert "x" not in anchored
    assert (outside["coordinates"], outside["clip"]) == ("axes", False)
    assert note["kind"] == "arrow"
    assert (note["head"], note["text"]) == ("open", "note")
    assert body["body"] == 1.0
    assert slash["coordinates"] == "axes"
    assert polygon["coordinates"] == "axes"
    svg = chart.svg()
    assert "sbmlsim-unclipped" in svg
    assert "sbmlsim-arrow" in svg
    with pytest.raises(ValueError, match="needs a position"):
        Chart().plot().text(None, 1, "x")
    with pytest.raises(ValueError, match="no position"):
        Chart().plot().text(0, 0, "x", loc="upper left")


def test_stacks_boxes_and_colour_bars() -> None:
    """Bars and histograms with a base, box styles and the new colour bars."""
    chart = Chart(rows=2, columns=2)
    bars = chart.plot(0, 0, x=ChartAxis(scale="category", categories=["a", "b"]))
    bars.bar(["a", "b"], [1, 2], base=[0.5, 1.0])
    bars.box(
        ["a"],
        [{"low_whisker": 0, "q1": 1, "median": 2, "q3": 3, "high_whisker": 4}],
        median_color="orange",
        whisker_opacity=0.4,
    )
    bars.colorbar("viridis", 0, 1, rows=2)
    hist = chart.plot(1, 0)
    hist.histogram([0, 1, 2], [1, 2], base=[1, 1], line="solid", width=1)
    hist.colorbar("viridis", 0, 1, placement="strip")
    alone = chart.plot(0, 1, row_span=2, legend=False)
    alone.colorbar("rdbu", -3, 5, placement="panel", label="score")
    spec = chart.spec()
    bar, box = spec["plots"][0]["elements"]
    assert bar["base"] == [0.5, 1.0]
    assert (box["median_color"], box["whisker_opacity"]) == ("#ffa500", 0.4)
    assert spec["plots"][0]["colorbar"]["rows"] == 2
    (histogram,) = spec["plots"][1]["elements"]
    assert histogram["base"] == [1.0, 1.0]
    assert histogram["style"]["line"] == {"type": "solid", "width": 1.0}
    assert spec["plots"][1]["colorbar"]["placement"] == "strip"
    assert spec["plots"][2]["colorbar"]["placement"] == "panel"
    svg = chart.svg()
    assert "sbmlsim-colorbar-panel" in svg
    with pytest.raises(ValueError, match="'strip' or 'panel'"):
        Chart().plot().colorbar("viridis", 0, 1, placement="left")  # ty: ignore[invalid-argument-type]
    with pytest.raises(ValueError, match="extends"):
        Chart().plot().colorbar("viridis", 0, 1, extend="up")  # ty: ignore[invalid-argument-type]


def test_legends_of_plots_and_of_the_figure() -> None:
    """Further legends, anchors, tuples, legends of the figure and row titles."""
    chart = Chart(
        rows=2,
        fonts={"plot_title_weight": "normal", "colorbar_label": 10},
        legends=[
            {"groups": ["ind"], "position": "right", "family": "monospace"},
            {"groups": ["s2"], "position": "bottom", "title": "studies"},
        ],
        row_titles=["healthy", "T2DM"],
    )
    plot = chart.plot(
        0,
        0,
        legends=[{"groups": ["s1"], "title": "studies", "loc": "lower left"}],
        legend_tuples=["ind"],
        legend_anchor=(1.0, 0.5),
        legend_loc="center left",
    )
    plot.curve([0, 1], [0, 1], label="simulation")
    plot.curve([0, 1], [1, 0], label="individuals", legend="ind", marker="square")
    plot.curve([0, 1], [1, 1], label="individuals", legend="ind", marker="triangle")
    plot.curve([0, 1], [0.5, 0.5], label="Smith2001", legend="s1")
    plot.curve([0, 1], [0.2, 0.2], label="Jones2010", legend="s2")
    chart.plot(1, 0)
    spec = chart.spec()
    assert spec["fonts"] == {"plot_title_weight": "normal", "colorbar_label": 10.0}
    assert spec["legends"][0] == {
        "groups": ["ind"],
        "position": "right",
        "family": "monospace",
    }
    assert spec["row_titles"] == ["healthy", "T2DM"]
    p = spec["plots"][0]
    assert p["legends"] == [{"groups": ["s1"], "title": "studies", "loc": "lower_left"}]
    assert p["legend_tuples"] == ["ind"]
    assert p["legend_anchor"] == [1.0, 0.5]
    geometry = sbmlsim_core.figure_geometry(chart.to_json())
    owners = {(e["owner"], e["legend"]) for e in geometry["legend_entries"]}
    assert ("figure", "ind") in owners
    assert ("p0", "s1") in owners
    svg = chart.svg()
    assert "sbmlsim-row-title" in svg
    with pytest.raises(ValueError, match="'groups'"):
        Chart(legends=[{"position": "right"}])


def test_fields_of_0_34_are_written_only_when_given() -> None:
    """A chart without the fields of 0.34.0 has none of them in its spec."""
    chart = Chart()
    plot = chart.plot()
    plot.bar([0, 1], [1, 2])
    plot.histogram([0, 1, 2], [1, 2])
    plot.box(
        [0], [{"low_whisker": 0, "q1": 1, "median": 2, "q3": 3, "high_whisker": 4}]
    )
    plot.colorbar("viridis", 0, 1)
    (p,) = chart.spec()["plots"]
    for element in p["elements"]:
        assert not {"edge_color", "edge_width", "median_opacity", "z"} & set(element)
    assert "tick_side" not in p["colorbar"]
    assert not {"legend_size", "legend_weight", "legend_family", "legend_frame"} & set(
        p
    )
    assert not {"tick_weight", "label_size"} & set(p["x"])


def test_the_room_of_the_tick_labels() -> None:
    """`tick_label_room` keeps the plot area whatever tick labels an axis draws."""

    def frame(ticks: list[float], labels: list[str], room: float | None) -> Chart:
        chart = Chart(width=300, height=200)

        def axis(label: str) -> ChartAxis:
            return ChartAxis(
                label=label,
                min=-1,
                max=1,
                ticks=ticks,
                tick_labels=labels,
                tick_label_room=room,
            )

        chart.plot(x=axis("t"), y=axis("c"))
        return chart

    states = [
        ([], []),
        ([0.0], ["0"]),
        ([-0.5, 0.0, 0.5], ["-0.0025", "0", "0.0012"]),
    ]
    (p,) = frame([], [], 50).spec()["plots"]
    assert (p["x"]["tick_label_room"], p["y"]["tick_label_room"]) == (50.0, 50.0)
    (p,) = frame([], [], None).spec()["plots"]
    assert "tick_label_room" not in p["x"]
    rects = [
        sbmlsim_core.figure_geometry(frame(ticks, labels, 50).to_json())["plots"][0][
            "rect"
        ]
        for ticks, labels in states
    ]
    assert rects[0] == rects[1] == rects[2]
    free = [
        sbmlsim_core.figure_geometry(frame(ticks, labels, None).to_json())["plots"][0][
            "rect"
        ]
        for ticks, labels in states
    ]
    assert free[0] != free[2]


def test_edges_medians_and_drawing_order() -> None:
    """Edges of bars and bins, the opacity of a median and `z` across the y axes."""
    chart = Chart()
    plot = chart.plot(
        x=ChartAxis(scale="category", categories=["a", "b"]),
        y2=ChartAxis(label="activity"),
    )
    plot.bar(["a", "b"], [6, 8], axis="y2", z=-1, label="activity", color="grey")
    plot.bar(
        ["a", "b"], [1, 2], edge_color="white", edge_width=1.5, label="low", id="low"
    )
    plot.histogram([0, 1, 2], [1, 2], edge_color="black", color="white", label="bins")
    plot.box(
        ["a"],
        [{"low_whisker": 0, "q1": 1, "median": 2, "q3": 3, "high_whisker": 4}],
        median_opacity=1.0,
        opacity=0.4,
    )
    activity, low, bins, box = chart.spec()["plots"][0]["elements"]
    assert activity["z"] == -1.0
    assert (low["edge_color"], low["edge_width"]) == ("#ffffff", 1.5)
    assert bins["edge_color"] == "#000000" and "edge_width" not in bins
    assert box["median_opacity"] == 1.0
    svg = chart.svg()
    # the bars of the right axis under those of the left one
    assert svg.index('data-element="e0"') < svg.index('data-element="low"')
    with pytest.raises(ValueError, match="width in pixels"):
        Chart().plot().bar([0], [1], edge_width=-1)
    with pytest.raises(ValueError, match="finite"):
        Chart().plot().curve([0], [1], z=math.nan)


def test_the_median_of_a_band_at_its_own_z() -> None:
    """`median_z` draws a band's median among the lines, the band one element."""
    chart = Chart(width=400, height=300, thinning=None)
    plot = chart.plot(legend=False)
    x = [0.0, 1.0, 2.0, 3.0]
    plot.band(
        x,
        [1, 2, 2, 1],
        [3, 4, 4, 3],
        median=[2, 3, 3, 2],
        z=-0.5,
        median_z=0,
        id="low",
    )
    plot.band(
        x, [2, 2.5, 2.5, 2], [5, 6, 6, 5], median=[3.5, 4, 4, 3.5], z=-0.5, id="high"
    )
    plot.band(x, [0, 0, 0, 0], [1, 1, 1, 1], median=[0.5] * 4, z=-0.5, median_z=0)
    plot.curve(x, [1, 1.5, 1.5, 1], id="line")
    low, high, plain, line = chart.spec()["plots"][0]["elements"]
    assert "median_z" not in high and "median_z" not in line
    assert low["median_z"] == 0.0 and isinstance(low["median_z"], float)
    assert plain["median_z"] == 0.0
    svg = chart.svg()
    groups = [
        (g.get("data-element"), "sbmlsim-median" in g.get("class", "").split())
        for g in ET.fromstring(svg).iter("{http://www.w3.org/2000/svg}g")
        if g.get("data-element") is not None
    ]
    # the areas at -0.5, then the medians and the line at 0, in the order they were added
    assert groups == [
        ("low", False),
        ("high", False),
        ("e2", False),
        ("low", True),
        ("e2", True),
        ("line", False),
    ]
    # the median of the low band lies in the area of the high one, which is drawn after the
    # area of the low band; the median drawn over it picks its own band, on its stroke too
    spec = chart.to_json()
    geometry = sbmlsim_core.figure_geometry(spec)
    rect = geometry["plots"][0]["rect"]
    scale_x, scale_y = geometry["plots"][0]["x"], geometry["plots"][0]["y"]
    px = (
        rect["x"]
        + (1 - scale_x["low"]) / (scale_x["high"] - scale_x["low"]) * rect["width"]
    )
    py = rect["y"] + rect["height"] * (
        1 - (3 - scale_y["low"]) / (scale_y["high"] - scale_y["low"])
    )
    hit = sbmlsim_core.pick(spec, px, py + 0.5, 5.0)
    assert hit is not None
    assert (hit["element"], hit["index"]) == ("low", 1)
    assert hit["values"] == {"x": 1.0, "low": 2.0, "high": 4.0, "median": 3.0}
    # off the stroke of the median the area of the high band, drawn after the low one
    hit = sbmlsim_core.pick(spec, px, py + 3.0, 5.0)
    assert hit is not None and hit["element"] == "high"
    with pytest.raises(ValueError, match="finite"):
        Chart().plot().band([0], [0], [1], median=[0.5], median_z=math.inf)


def test_legend_fonts_frames_and_legends_above_and_under_columns() -> None:
    """The fonts and frames of legends, legends of the figure on top and by column."""
    chart = Chart(
        width=700,
        columns=3,
        fonts={"colorbar_tick": 9, "colorbar_label_weight": "bold"},
        legends=[
            {"groups": ["h"], "position": "top", "size": 10, "frame": False},
            {"groups": ["p"], "position": "bottom", "column": 0, "weight": "bold"},
        ],
    )
    a = chart.plot(
        0,
        0,
        legend_anchor=(1.02, 1.0),
        legend_loc="upper left",
        legend_size=9,
        legend_weight="bold",
        legend_family="monospace",
        legend_frame=False,
        legends=[{"groups": ["o"], "size": 12, "frame": False, "loc": "lower left"}],
        x=ChartAxis(tick_weight="bold", label="t", label_size=9),
    )
    a.curve([0, 1], [0, 1], label="healthy", legend="h")
    a.curve([0, 1], [1, 0], label="proximal", legend="p")
    a.curve([0, 1], [0.5, 0.5], label="own")
    a.curve([0, 1], [0.2, 0.2], label="observed", legend="o")
    chart.plot(0, 1)
    spec = chart.spec()
    assert spec["fonts"] == {"colorbar_tick": 9.0, "colorbar_label_weight": "bold"}
    assert spec["legends"] == [
        {"groups": ["h"], "position": "top", "size": 10.0, "frame": False},
        {"groups": ["p"], "position": "bottom", "weight": "bold", "column": 0},
    ]
    p = spec["plots"][0]
    assert (p["legend_size"], p["legend_weight"], p["legend_family"]) == (
        9.0,
        "bold",
        "monospace",
    )
    assert p["legend_frame"] is False
    assert p["legends"] == [
        {"groups": ["o"], "loc": "lower_left", "size": 12.0, "frame": False}
    ]
    assert (p["x"]["tick_weight"], p["x"]["label_size"]) == ("bold", 9.0)
    geometry = sbmlsim_core.figure_geometry(chart.to_json())
    figure = [e for e in geometry["legend_entries"] if e["owner"] == "figure"]
    panels = [q["rect"] for q in geometry["plots"]]
    assert figure[0]["rect"]["y"] < min(r["y"] for r in panels)
    assert geometry["height"] > 360


def test_colour_bars_below_a_row_and_their_tick_side() -> None:
    """A colour bar below the panels of its row and the side of its ticks."""
    chart = Chart(rows=2)
    chart.plot(0, 0).colorbar("viridis", 0, 1, placement="inset", tick_side="top")
    chart.plot(1, 0).colorbar("magma", 0, 12, placement="bottom", label="AUC")
    spec = chart.spec()
    assert spec["plots"][0]["colorbar"]["tick_side"] == "top"
    assert spec["plots"][1]["colorbar"]["placement"] == "bottom"
    assert "sbmlsim-colorbar-bottom" in chart.svg()
    with pytest.raises(ValueError, match="'top' or 'bottom'"):
        Chart().plot().colorbar("viridis", 0, 1, tick_side="top")


def test_an_image_under_its_data() -> None:
    """An image of an array, of PNG bytes and of base64, over its extent."""
    pixels = np.zeros((3, 4, 3), dtype=np.uint8)
    pixels[0, 0] = (214, 39, 40)
    chart = Chart()
    plot = chart.plot(x=ChartAxis(label="time", unit="hr"), aspect="equal")
    curve = plot.curve([1, 2], [3, 4], label="digitized")
    first = plot.image(pixels, (0, 24, 0, 18), opacity=0.8)
    png = sbmlsim_core.image_png(pixels)
    plot.image(base64.b64decode(png), (0, 1, 0, 1), origin="lower")
    plot.image(png, (20, 24, 15, 18), interpolation="nearest", z=1)
    spec = chart.spec()
    _, image, lower, nearest = spec["plots"][0]["elements"]
    assert image["kind"] == "image" and image["id"] == first
    assert image["png"] == png and image["extent"] == [0.0, 24.0, 0.0, 18.0]
    assert image["style"]["opacity"] == 0.8
    assert "origin" not in image and "interpolation" not in image and "z" not in image
    assert lower["png"] == png and lower["origin"] == "lower"
    assert nearest["interpolation"] == "nearest" and nearest["z"] == 1.0
    svg = chart.svg()
    assert svg.count("data:image/png;base64,") == 3
    # an image under the elements added before it
    assert svg.index(f'data-element="{first}"') < svg.index(f'data-element="{curve}"')
    with pytest.raises(ValueError, match="extent"):
        plot.image(png, (0, 1, 0))
    with pytest.raises(ValueError, match="origin"):
        plot.image(png, (0, 1, 0, 1), origin="top")  # ty: ignore[invalid-argument-type]
    with pytest.raises(ValueError, match="shape"):
        plot.image(np.zeros((2, 2)), (0, 1, 0, 1))


def _hidden(length: float) -> ChartAxis:
    """Get an axis from 0 to a length in pixels which draws nothing."""
    return ChartAxis(
        min=0.0,
        max=length,
        label_visible=False,
        ticks_visible=False,
        tick_marks_visible=False,
        line_visible=False,
    )


def _setup(*, drawing: bool) -> Chart:
    """Get a drawing of two parts, each a group of a shape and a label in the ink."""
    chart = Chart(300, 200, title="setup", drawing=drawing, thinning=None)
    plot = chart.plot(x=_hidden(300), y=_hidden(200), legend=False)
    with plot.group("reservoir"):
        plot.polygon(
            [[(10, 40), (80, 40), (80, 160), (10, 160)]],
            id="reservoir-shape",
            color="currentColor",
            fill="currentColor",
            fill_opacity=0.1,
        )
    plot.curve([80, 220], [100, 100], id="tube", color="CurrentColor", width=3)
    with plot.group("reservoir"):
        plot.text(45, 20, "reservoir", id="reservoir-label", color="currentColor")
    with plot.group("pump") as pump:
        assert pump == "pump"
        plot.polygon(
            [[(220, 30), (290, 30), (290, 90), (220, 90)]],
            id="pump-shape",
            color="currentColor",
        )
        plot.text(255, 120, "pump", id="pump-label", color="currentColor")
    return chart


def test_current_color_is_kept() -> None:
    """`currentColor`, in any case, is the colour of the text of the page (0.55.0)."""
    chart = _setup(drawing=False)
    elements = chart.spec()["plots"][0]["elements"]
    assert {e["style"]["color"] for e in elements} == {"currentColor"}
    assert elements[0]["style"]["fill"]["color"] == "currentColor"
    svg = chart.svg()
    assert 'stroke="currentColor"' in svg and 'fill="currentColor"' in svg
    assert "#000000" not in svg


def test_a_group_draws_its_elements_in_one_group() -> None:
    """The elements added in `group` are drawn in one group of their id (0.55.0)."""
    chart = _setup(drawing=False)
    elements = chart.spec()["plots"][0]["elements"]
    assert [e.get("group") for e in elements] == [
        "reservoir",
        None,
        "reservoir",
        "pump",
        "pump",
    ]
    root = ET.fromstring(chart.svg())
    ns = "{http://www.w3.org/2000/svg}"
    panel = next(g for g in root.iter(f"{ns}g") if g.get("class") == "charton-plot")
    drawn = [
        (g.get("data-element"), [c.get("data-element") for c in g])
        for g in panel
        if g.get("data-element") is not None
    ]
    # the label of the reservoir drawn with its shape, before the tube
    assert drawn == [
        ("reservoir", ["reservoir-shape", "reservoir-label"]),
        ("tube", [None]),
        ("pump", ["pump-shape", "pump-label"]),
    ]
    assert panel[0].get("class") == "sbmlsim-group"


def test_groups_are_checked() -> None:
    chart = Chart(columns=2)
    left, right = chart.plot(0, 0), chart.plot(0, 1)
    with left.group("part"):
        left.curve([0, 1], [0, 1], id="line")
    with (
        pytest.raises(ValueError, match="of the plot 'p0' already"),
        right.group("part"),
    ):
        pass
    with pytest.raises(ValueError, match="id of an element"), left.group("line"):
        pass
    with pytest.raises(ValueError, match="a group of the id 'part'"):
        left.curve([0, 1], [0, 1], id="part")
    with (
        pytest.raises(ValueError, match="do not nest"),
        left.group("outer"),
        left.group("inner"),
    ):
        pass
    with pytest.raises(ValueError, match="unclipped"), left.group("part"):
        left.text(0.5, 0.5, "free", clip=False)
    with pytest.raises(ValueError, match="not empty"), left.group(""):
        pass
    # the group ends with its block, also when it raises
    with pytest.raises(RuntimeError), left.group("part"):
        raise RuntimeError
    left.curve([0, 1], [1, 0], id="after")
    assert "group" not in chart.spec()["plots"][0]["elements"][-1]


def test_a_drawing_is_its_panel_on_no_paper() -> None:
    """A drawing has no paper and is as large as its panel (0.55.0)."""
    chart = _setup(drawing=True)
    assert chart.spec()["drawing"] is True
    assert "drawing" not in _setup(drawing=False).spec()
    root = ET.fromstring(chart.svg())
    assert (root.get("width"), root.get("height")) == ("300", "200")
    assert root.get("viewBox") == "0 0 300 200"
    svg = chart.svg()
    assert "charton-background" not in svg and "sbmlsim-figure-title" not in svg
    geometry = sbmlsim_core.figure_geometry(chart.to_json())
    assert (geometry["width"], geometry["height"]) == (300.0, 200.0)
    assert geometry["plots"][0]["rect"] == {
        "x": 0.0,
        "y": 0.0,
        "width": 300.0,
        "height": 200.0,
    }
    # the PNG draws the ink of the light theme on white
    png = chart.png(dpi=72)
    assert png.startswith(PNG_SIGNATURE)


def _log_svg(
    y: np.ndarray, low: np.ndarray, scale: Literal["linear", "log"] = "log"
) -> str:
    """The SVG of a curve, one with markers and error bars and a band on a y axis of `scale`.

    The ids of the SVG, which carry a hash of the spec, are left out.
    """
    t = np.linspace(0.0, 144.0, 1441)
    chart = Chart()
    plot = chart.plot(x=ChartAxis("time", unit="h"), y=ChartAxis("c", scale=scale))
    plot.curve(t, y, id="c")
    plot.curve(t[::100], y[::100], yerr=0.1 * y[::100], marker="circle", line="none")
    plot.band(t, low, np.full(t.shape, 50.0))
    return re.sub(r"sbmlsim-[0-9a-f]{12}-", "sbmlsim-", chart.svg())


@pytest.mark.parametrize("value", [0.0, -1.0])
def test_a_value_which_is_not_positive_is_a_gap_of_a_log_axis(value: float) -> None:
    """On a log axis 0 or a negative value draws as NaN, the thinning included.

    An oral dose: 0 at the start and a zero in the middle. The line starts at the first
    positive value, without a segment down to the lower end of the axis, and breaks at
    the zero in the middle; the markers, the error bars, the band and the limits of the
    axis are those of NaN at these points.
    """
    t = np.linspace(0.0, 144.0, 1441)
    y = 40.0 * (np.exp(-0.01 * t) - np.exp(-2.0 * t))
    y[720] = value
    low = 0.5 * y
    gap_y, gap_low = y.copy(), low.copy()
    gap_y[[0, 720]] = np.nan
    gap_low[[0, 720]] = np.nan
    svg = _log_svg(y, low)
    assert y[0] == 0.0
    assert svg == _log_svg(gap_y, gap_low)
    # the line of the first curve is two runs
    root = ET.fromstring(svg)
    paths = [
        p.get("d", "")
        for g in root.iter("{http://www.w3.org/2000/svg}g")
        if g.get("data-element") == "c"
        for p in g.iter("{http://www.w3.org/2000/svg}path")
    ]
    assert len(paths) == 2, paths
    # on a linear axis the same values are points
    assert _log_svg(y, low, "linear") != _log_svg(gap_y, gap_low, "linear")


def _y_limits(chart: Chart) -> tuple[float, float]:
    """The limits of the y axis of the one plot of a chart."""
    (panel,) = sbmlsim_core.figure_geometry(chart.to_json())["plots"]
    return panel["y"]["low"], panel["y"]["high"]


def test_a_quantity_which_is_not_negative_starts_at_0() -> None:
    """A linear y axis of values at 0 or above starts at 0 and cuts the bars below 0."""
    chart = Chart()
    plot = chart.plot()
    plot.curve([0, 12, 24, 36], [0.0, 4.6, 9.0, 3.0], yerr=[0.0, 5.2, 1.0, 0.5])
    plot.curve([0, 12, 24, 36], [0.0, 3.0, 5.0, 2.0], marker="circle", line="none")
    low, high = _y_limits(chart)
    assert low == 0.0
    assert high > 10.0
    # the marker of the point at 0 on the lower edge is drawn whole
    assert "-clip-panel" in chart.svg()


def test_a_given_minimum_a_negative_value_and_a_log_axis_keep_their_limits() -> None:
    """A given lower end wins, a value below 0 keeps the margin, a log axis its decades."""
    given = Chart()
    given.plot(y=ChartAxis(min=-2.0)).curve([0, 1], [0.0, 4.0], yerr=[1.0, 1.0])
    assert _y_limits(given)[0] == -2.0
    negative = Chart()
    negative.plot().curve([0, 1], [-1.0, 4.0])
    assert _y_limits(negative)[0] < -1.0
    log = Chart()
    log.plot(y=ChartAxis(scale="log")).curve([0, 1, 2], [0.1, 1.0, 10.0])
    low, high = _y_limits(log)
    assert 0.0 < low < 0.1
    assert high > 10.0


def test_json_is_compact_and_exact(tmp_path: Path) -> None:
    """The JSON has no space between its tokens and gives back every double."""
    chart = Chart()
    x = [0.1 * k for k in range(50)]
    y = [1.0 / 3.0 + k * 1e-17 for k in range(50)]
    chart.plot().curve(x, y)
    text = chart.save(tmp_path / "chart.json").read_text(encoding="utf-8")
    assert ", " not in text and ": " not in text and "\n" not in text
    assert json.loads(text) == chart.spec()
