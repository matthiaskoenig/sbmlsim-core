"""The figures: their SVG and PNG, their geometry and picks, and their colour scales."""

import base64
import json
import os
import struct
import time
from pathlib import Path
from typing import Any

import numpy
import pytest
import sbmlsim_core

ROOT = Path(__file__).resolve().parents[2]
PLOT = ROOT / "crates" / "plot" / "tests"

CURVE = {
    "contract": "figure/1",
    "width": 600,
    "height": 400,
    "grid": {"rows": 1, "columns": 1},
    "plots": [
        {
            "id": "p",
            "row": 0,
            "column": 0,
            "x": {"label": "t"},
            "y": {"label": "c"},
            "elements": [
                {
                    "id": "c",
                    "label": "conc",
                    "kind": "curve",
                    "x": [0, 1, 2, 3, 4],
                    "y": [1, 4, 2, 8, 5],
                }
            ],
        }
    ],
}


def test_contract() -> None:
    assert sbmlsim_core.FIGURE_CONTRACT == "figure/1"


def test_render_svg_fixture() -> None:
    spec = (PLOT / "specs" / "benchmark.json").read_text(encoding="utf-8")
    golden = (PLOT / "golden" / "benchmark.svg").read_text(encoding="utf-8")
    assert sbmlsim_core.render_svg(spec) == golden


def test_render_svg_colorbars_fixture() -> None:
    spec = (PLOT / "specs" / "v028.json").read_text(encoding="utf-8")
    golden = (PLOT / "golden" / "v028.svg").read_text(encoding="utf-8")
    assert sbmlsim_core.render_svg(spec) == golden


def test_invalid_spec_value_error() -> None:
    spec = json.loads((PLOT / "specs" / "benchmark.json").read_text(encoding="utf-8"))
    spec["plots"][0]["elements"][0]["y"] = spec["plots"][0]["elements"][0]["y"][:-1]
    with pytest.raises(ValueError, match=r"plots\[0\]\.elements\[0\]\.y"):
        sbmlsim_core.render_svg(json.dumps(spec))
    with pytest.raises(ValueError):
        sbmlsim_core.figure_geometry("{")


def test_render_png_size() -> None:
    png = sbmlsim_core.render_png(json.dumps(CURVE), 144.0)
    assert png[:8] == b"\x89PNG\r\n\x1a\n"
    width, height = struct.unpack(">II", png[16:24])
    assert (width, height) == (1200, 800)
    default = sbmlsim_core.render_png(json.dumps(CURVE))
    assert struct.unpack(">II", default[16:24]) == (1200, 800)


def test_render_png_threads() -> None:
    # the same PNG on any number of threads (since 0.50.0); the variable
    # SBMLSIM_CORE_PNG_THREADS, which bounds them without a number, is tested in
    # the crate (png_threads_follow_the_variable), the bytes not telling it
    spec = json.dumps(CURVE)
    one = sbmlsim_core.render_png(spec, 144.0, threads=1)
    assert sbmlsim_core.render_png(spec, 144.0, threads=3) == one
    for wrong in (0, -1, -(2**70)):
        with pytest.raises(ValueError, match="threads must be at least 1"):
            sbmlsim_core.render_png(spec, 144.0, threads=wrong)
    # an int and nothing else: no bool, no float, no text
    for wrong in (2.5, True, "2"):
        with pytest.raises(TypeError, match="threads must be an int"):
            sbmlsim_core.render_png(spec, 144.0, threads=wrong)  # ty: ignore[invalid-argument-type]


def test_render_png_error() -> None:
    with pytest.raises(ValueError):
        sbmlsim_core.render_png("{}")
    # 600 x 400 at 1224 dpi is 10200 x 6800 pixels, more than the 64 Mpx of an image
    with pytest.raises(RuntimeError, match=r"10200 by 6800 pixels"):
        sbmlsim_core.render_png(json.dumps(CURVE), 72.0 * 17)
    with pytest.raises(RuntimeError, match="dpi"):
        sbmlsim_core.render_png(json.dumps(CURVE), 0.0)


def test_nan_is_no_json() -> None:
    spec = json.loads(json.dumps(CURVE))
    spec["plots"][0]["elements"][0]["y"][1] = float("nan")
    # json.dumps writes the token NaN, which is no JSON: the error names the gap of JSON
    with pytest.raises(
        ValueError, match=r"plots\[0\]\.elements\[0\]\.y\[1\]: .*`null`"
    ):
        sbmlsim_core.render_svg(json.dumps(spec))
    # a gap written as None is null
    spec["plots"][0]["elements"][0]["y"][1] = None
    assert sbmlsim_core.render_svg(json.dumps(spec, allow_nan=False)).startswith("<svg")


def test_geometry_reports_the_drawn_size() -> None:
    geometry: dict[str, Any] = sbmlsim_core.figure_geometry(json.dumps(CURVE))
    assert (geometry["width"], geometry["height"]) == (600, 400)
    outside = {**CURVE, "legend": {"position": "outside"}}
    spec = json.dumps(outside)
    geometry = sbmlsim_core.figure_geometry(spec)
    assert geometry["width"] > 600
    svg = sbmlsim_core.render_svg(spec)
    assert f' width="{geometry["width"]:g}"' in svg.split(">", 1)[0]
    png = sbmlsim_core.render_png(spec, 144.0)
    assert struct.unpack(">II", png[16:24]) == (
        round(geometry["width"] * 2),
        round(geometry["height"] * 2),
    )


def test_geometry_and_pick() -> None:
    spec = json.dumps(CURVE)
    geometry: dict[str, Any] = sbmlsim_core.figure_geometry(spec)
    plot = geometry["plots"][0]
    assert plot["id"] == "p"
    rect, sx, sy = plot["rect"], plot["x"], plot["y"]
    px = rect["x"] + (3 - sx["low"]) / (sx["high"] - sx["low"]) * rect["width"]
    py = (
        rect["y"]
        + rect["height"]
        - (8 - sy["low"]) / (sy["high"] - sy["low"]) * rect["height"]
    )
    hit = sbmlsim_core.pick(spec, px + 1.0, py - 1.0, 5.0)
    assert hit is not None
    assert (hit["plot"], hit["element"], hit["index"]) == ("p", "c", 3)
    assert hit["values"]["y"] == 8.0
    assert sbmlsim_core.pick(spec, -50.0, -50.0) is None


def test_series_color_is_the_colour_of_the_cycle() -> None:
    """The colours the renderer gives the bands of a plot without a colour of their own."""
    assert sbmlsim_core.series_color(0, 2) == "#440154"
    assert sbmlsim_core.series_color(1, 2) == "#1e9c89"
    spec = json.loads(json.dumps(CURVE))
    spec["plots"][0]["elements"] = [
        {"id": "a", "kind": "band", "x": [0, 1], "low": [0, 1], "high": [1, 2]},
        {"id": "b", "kind": "band", "x": [0, 1], "low": [2, 3], "high": [3, 4]},
    ]
    svg = sbmlsim_core.render_svg(json.dumps(spec))
    assert "#440154" in svg and "#1e9c89" in svg
    with pytest.raises(ValueError, match="none of them"):
        sbmlsim_core.series_color(2, 2)


def test_color_scale_viridis() -> None:
    colors = sbmlsim_core.color_scale(
        "viridis", 0.0, 1.0, [0.0, 0.5, 1.0, float("nan")]
    )
    assert len(colors) == 4
    assert colors[0] == "#440154"
    assert colors[2] == "#fde725"
    assert colors[3] == "#d3d3d3"
    assert len(sbmlsim_core.color_scale("rdbu", -1.0, 1.0, [0.0], center=0.0)) == 1
    assert len(sbmlsim_core.color_scale("magma", 1.0, 100.0, [10.0], log=True)) == 1


def test_color_scale_part_of_the_map() -> None:
    # the lines of a scan on viridis over 0..0.85: the high end takes the colour at 0.85
    full = sbmlsim_core.color_scale("viridis", 0.0, 1.0, [0.0, 0.85])
    part = sbmlsim_core.color_scale("viridis", 2.0, 8.0, [2.0, 8.0, 100.0], end=0.85)
    assert part == [full[0], full[1], full[1]]
    assert part[1] != "#fde725"
    shifted = sbmlsim_core.color_scale("viridis", 0.0, 1.0, [0.0], start=0.5)
    assert shifted == sbmlsim_core.color_scale("viridis", 0.0, 1.0, [0.5])
    for start, end in [(-0.1, 1.0), (0.0, 1.5), (0.5, 0.5), (0.6, 0.4)]:
        with pytest.raises(ValueError, match="start"):
            sbmlsim_core.color_scale("viridis", 0.0, 1.0, [0.5], start=start, end=end)


def test_colorbars_render() -> None:
    spec = {
        "contract": "figure/1",
        "width": 500,
        "height": 400,
        "grid": {"rows": 1, "columns": 1},
        "plots": [
            {
                "id": "p",
                "row": 0,
                "column": 0,
                "x": {},
                "y": {},
                "colorbars": [
                    {
                        "scale": {"name": "viridis", "low": 0, "high": 3, "end": 0.85},
                        "categorical": True,
                        "ticks": [0, 1, 2, 3],
                        "tick_labels": ["a", "b", "c", "d"],
                    },
                    {"scale": {"name": "magma", "low": 1, "high": 100, "log": True}},
                ],
                "elements": [{"id": "c", "kind": "curve", "x": [0, 1], "y": [0, 1]}],
            }
        ],
    }
    svg = sbmlsim_core.render_svg(json.dumps(spec))
    assert svg.count('class="sbmlsim-colorbar"') == 2
    for color in sbmlsim_core.color_scale("viridis", 0, 3, [0, 1, 2, 3], end=0.85):
        assert f'fill="{color}"' in svg


def test_plot_wasm_magic() -> None:
    wasm = sbmlsim_core.plot_wasm()
    assert isinstance(wasm, bytes)
    assert wasm.startswith(b"\0asm\x01\0\0\0")
    assert wasm not in sbmlsim_core.runtime_wasm().values()


def test_color_scale_unknown_name() -> None:
    with pytest.raises(ValueError, match="viridis"):
        sbmlsim_core.color_scale("jet", 0.0, 1.0, [0.5])
    # the name of matplotlib in its case is refused with the name of the spec
    with pytest.raises(ValueError, match="did you mean `blues`"):
        sbmlsim_core.color_scale("Blues", 0.0, 1.0, [0.5])


def test_color_scales_of_matplotlib() -> None:
    names = sbmlsim_core.COLOR_SCALES
    assert len(names) == 108
    for name in ["viridis", "magma", "rdbu", "coolwarm", "greys", "blues", "purd_r"]:
        assert name in names
    # the ends of matplotlib's maps, and of their reversals
    assert sbmlsim_core.color_scale("blues", 0.0, 1.0, [0.0, 1.0]) == [
        "#f7fbff",
        "#08306b",
    ]
    assert sbmlsim_core.color_scale("blues_r", 0.0, 1.0, [0.0, 1.0]) == [
        "#08306b",
        "#f7fbff",
    ]
    assert sbmlsim_core.color_scale("ylorrd", 0.0, 1.0, [0.0, 1.0]) == [
        "#ffffcc",
        "#800026",
    ]


def test_fields_of_0_30_render() -> None:
    # the spec of the renderer's fixture of the fields since 0.30.0
    spec = (PLOT / "specs" / "v030.json").read_text(encoding="utf-8")
    svg = sbmlsim_core.render_svg(spec)
    # the golden has no-break spaces, which a locale encoding of windows misreads
    assert svg == (PLOT / "golden" / "v030.svg").read_text(encoding="utf-8")
    geometry = sbmlsim_core.figure_geometry(spec)
    lobule = next(p for p in geometry["plots"] if p["id"] == "lobule")
    per_x = lobule["rect"]["width"] / (lobule["x"]["high"] - lobule["x"]["low"])
    per_y = lobule["rect"]["height"] / (lobule["y"]["high"] - lobule["y"]["low"])
    assert per_y == pytest.approx(per_x)
    space_time = next(p for p in geometry["plots"] if p["id"] == "space_time")
    assert space_time["x"]["kind"] == "linear"


def test_color_scale_of_stops() -> None:
    # matplotlib's LinearSegmentedColormap.from_list of the same stops
    stops = [(0.0, "#006d77"), (0.3, "#2a9d4b"), (0.6, "#74c69d"), (1.0, "#d8f3dc")]
    assert sbmlsim_core.color_scale(stops, 0.0, 1.0, [0.0, 0.1, 0.45, 1.0]) == [
        "#006d77",
        "#0e7d69",
        "#4fb274",
        "#d8f3dc",
    ]
    with pytest.raises(ValueError, match="stop 1: the last stop must be at 1"):
        sbmlsim_core.color_scale([(0.0, "#000000"), (0.9, "#ffffff")], 0.0, 1.0, [0.5])


def test_text_width_of_a_family() -> None:
    # a monospace text is 0.6 of the size per character, the dot operator of a unit is measured
    assert sbmlsim_core.text_width(
        "AUC  12.40", 10.0, family="monospace"
    ) == pytest.approx(60.0)
    assert sbmlsim_core.text_width("mg\u22c5l", 10.0) > sbmlsim_core.text_width(
        "mgl", 10.0
    )
    with pytest.raises(ValueError, match="unknown font family"):
        sbmlsim_core.text_width("x", 10.0, family="serif")


def test_fields_of_0_31_render() -> None:
    # the specs of the renderer's fixtures of the fields since 0.31.0
    for name in ["v031", "v031_legend", "v031_text"]:
        spec = (PLOT / "specs" / f"{name}.json").read_text(encoding="utf-8")
        svg = sbmlsim_core.render_svg(spec)
        assert svg == (PLOT / "golden" / f"{name}.svg").read_text(encoding="utf-8")
    legend = (PLOT / "specs" / "v031_legend.json").read_text(encoding="utf-8")
    geometry = sbmlsim_core.figure_geometry(legend)
    assert {e["owner"] for e in geometry["legend_entries"]} == {"figure"}


def test_fields_of_0_32_render() -> None:
    # the specs of the renderer's fixtures of the fields since 0.33.0
    for name in ["v033", "v033_legend"]:
        spec = (PLOT / "specs" / f"{name}.json").read_text(encoding="utf-8")
        svg = sbmlsim_core.render_svg(spec)
        assert svg == (PLOT / "golden" / f"{name}.svg").read_text(encoding="utf-8")
    geometry = sbmlsim_core.figure_geometry(spec)
    owners = {e["owner"] for e in geometry["legend_entries"]}
    assert {"figure", "a", "b"} <= owners


def test_fields_of_0_34_render() -> None:
    # the specs of the renderer's fixtures of the fields since 0.34.0
    for name in ["v034", "v034_legend"]:
        spec = (PLOT / "specs" / f"{name}.json").read_text(encoding="utf-8")
        svg = sbmlsim_core.render_svg(spec)
        assert svg == (PLOT / "golden" / f"{name}.svg").read_text(encoding="utf-8")
    # the legends of the figure above and below the grid, the image drawn into the PNG
    geometry = sbmlsim_core.figure_geometry(spec)
    figure = [e["legend"] for e in geometry["legend_entries"] if e["owner"] == "figure"]
    assert figure == ["healthy", "cirrhosis", "proximal", "distal"]
    spec = (PLOT / "specs" / "v034.json").read_text(encoding="utf-8")
    assert sbmlsim_core.render_png(spec, 72.0).startswith(b"\x89PNG")


def test_image_png() -> None:
    # an image element of an RGB array of bytes and of an RGBA array of shares
    rgb = numpy.zeros((2, 3, 3), dtype=numpy.uint8)
    rgb[0, 0] = (214, 39, 40)
    png = base64.b64decode(sbmlsim_core.image_png(rgb))
    assert png.startswith(b"\x89PNG\r\n\x1a\n")
    assert png[16:24] == (3).to_bytes(4, "big") + (2).to_bytes(4, "big")
    rgba = numpy.full((1, 1, 4), 0.5)
    spec = json.dumps(
        {
            "contract": "figure/1",
            "width": 200,
            "height": 150,
            "grid": {"rows": 1, "columns": 1},
            "plots": [
                {
                    "id": "p",
                    "row": 0,
                    "column": 0,
                    "x": {},
                    "y": {},
                    "elements": [
                        {
                            "id": "scan",
                            "kind": "image",
                            "png": sbmlsim_core.image_png(rgba),
                            "extent": [0, 1, 0, 1],
                        }
                    ],
                }
            ],
        }
    )
    assert "data:image/png;base64," in sbmlsim_core.render_svg(spec)
    with pytest.raises(ValueError, match="shape"):
        sbmlsim_core.image_png(numpy.zeros((2, 3)))
    with pytest.raises(ValueError, match="between 0 and 1"):
        sbmlsim_core.image_png(numpy.full((1, 1, 3), 2.0))
    with pytest.raises(ValueError, match="png"):
        sbmlsim_core.render_svg(spec.replace(sbmlsim_core.image_png(rgba), "abc"))


def test_color_scale_of_a_power() -> None:
    # matplotlib's PowerNorm(2): 0.5 takes the colour of 0.25
    assert sbmlsim_core.color_scale("viridis", 0.0, 1.0, [0.5], gamma=2.0) == (
        sbmlsim_core.color_scale("viridis", 0.0, 1.0, [0.25])
    )
    with pytest.raises(ValueError, match="gamma"):
        sbmlsim_core.color_scale("viridis", 0.0, 1.0, [0.5], gamma=0.0)


@pytest.mark.skipif(
    bool(os.environ.get("CI")) and os.environ.get("SBMLSIM_CORE_BENCH") != "1",
    reason="timing on CI needs SBMLSIM_CORE_BENCH=1",
)
def test_benchmark_time() -> None:
    """The benchmark figure renders in less than 5 ms of CPU.

    The time is the CPU time of the process and the fastest of the renders, so
    a machine which runs other work beside the tests (a build, another test
    run) does not fail the test, where the median of the wall clock went above
    the limit under load.
    """
    spec = (PLOT / "specs" / "benchmark.json").read_text(encoding="utf-8")
    times = []
    for _ in range(50):
        start = time.process_time()
        sbmlsim_core.render_svg(spec)
        times.append(time.process_time() - start)
    assert min(times) < 0.005


def test_text_width_is_the_measure_of_the_renderer() -> None:
    assert sbmlsim_core.text_width("Smith2001", 13.0, True) == pytest.approx(
        68.08, abs=0.01
    )
    assert sbmlsim_core.text_width("", 13.0) == 0.0
    assert sbmlsim_core.text_width("abc", 20.0) == pytest.approx(
        2 * sbmlsim_core.text_width("abc", 10.0)
    )


def test_text_width_bold_and_lines() -> None:
    assert sbmlsim_core.text_width(
        "Smith2001", 13.0, bold=True
    ) > sbmlsim_core.text_width("Smith2001", 13.0)
    wide, narrow = "Smith2001", "Lee"
    assert sbmlsim_core.text_width(
        f"{narrow}\n{wide}", 13.0
    ) == sbmlsim_core.text_width(wide, 13.0)
    assert sbmlsim_core.text_width(
        f"{wide}\n{narrow}", 13.0, True
    ) == sbmlsim_core.text_width(wide, 13.0, True)
