"""The normalization of the colours of a style."""

import pytest
from sbmlsim_core.chart._xkcd_colors import XKCD
from sbmlsim_core.chart.colors import (
    CSS4,
    CURRENT_COLOR,
    CYCLE,
    TABLEAU,
    color_alpha,
    normalize_color,
)


def test_tables_equal_matplotlib() -> None:
    colors = pytest.importorskip("matplotlib.colors")
    for name in CSS4:
        assert normalize_color(name) == colors.to_hex(name), name
    assert len(CSS4) == len(colors.CSS4_COLORS)
    for name in TABLEAU:
        assert normalize_color(f"tab:{name}") == colors.to_hex(f"tab:{name}")
    for k in range(10):
        assert normalize_color(f"C{k}") == colors.to_hex(f"C{k}") == CYCLE[k]


def test_every_named_colour_of_matplotlib() -> None:
    """Every name matplotlib takes, `grey` for `gray` in a table included."""
    colors = pytest.importorskip("matplotlib.colors")
    names = colors.get_named_colors_mapping()
    assert "tab:grey" in names and "xkcd:cool grey" in names
    for name in names:
        assert normalize_color(name) == colors.to_hex(name), name


def test_case_padding_and_none() -> None:
    assert normalize_color("  DimGrey ") == "#696969"
    assert normalize_color("TAB:Red") == "#d62728"
    assert normalize_color("none") is None and normalize_color(None) is None


def test_hex_and_alpha() -> None:
    assert normalize_color("#F0a") == "#ff00aa"
    assert normalize_color("#ff000080") == "#ff0000"
    assert color_alpha("#ff000080") == ("#ff0000", 128 / 255)
    assert color_alpha("#f008")[0] == "#ff0000"
    assert color_alpha("red") == ("#ff0000", 1.0)
    assert color_alpha((1.0, 0.0, 0.0, 0.5)) == ("#ff0000", 0.5)
    assert normalize_color((0.0, 0.0, 1.0)) == "#0000ff"


def test_unknown_colours_raise() -> None:
    for bad in ("notacolour", "#12", "#gggggg", "C10", (2.0, 0.0, 0.0)):
        with pytest.raises(ValueError, match="unknown colour"):
            normalize_color(bad)


def test_shorthands_equal_matplotlib() -> None:
    colors = pytest.importorskip("matplotlib.colors")
    for name in "bgrcmykw":
        assert normalize_color(name) == colors.to_hex(name), name
    for grey in ("0", "0.4", "0.75", "1", "1.0", ".5"):
        assert normalize_color(grey) == colors.to_hex(grey), grey
    for name in XKCD:
        assert normalize_color(f"xkcd:{name}") == colors.to_hex(f"xkcd:{name}"), name
    assert len(XKCD) == len(colors.XKCD_COLORS)
    assert normalize_color("XKCD:Sky Blue") == colors.to_hex("xkcd:sky blue")


def test_grey_levels_outside_of_0_and_1_raise() -> None:
    for bad in ("1.5", "-0.1", "nan"):
        with pytest.raises(ValueError, match="unknown colour"):
            normalize_color(bad)


def test_current_color_is_kept_in_any_case() -> None:
    """`currentColor` is the colour of the text of the page (since 0.55.0)."""
    assert CURRENT_COLOR == "currentColor"
    for text in ("currentColor", "currentcolor", " CURRENTCOLOR "):
        assert normalize_color(text) == CURRENT_COLOR
        assert color_alpha(text) == (CURRENT_COLOR, 1.0)
