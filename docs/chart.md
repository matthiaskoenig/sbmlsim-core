# Charts

`sbmlsim_core.chart` builds [figure/1](plot.md#the-contract-figure1) specs in python: a `Chart` is a grid of plots, drawn by the renderer of the package (`sbmlsim_core.render_svg`, `render_png`). [sbmlsim](https://matthiaskoenig.github.io/sbmlsim/plotting/) re-exports it as `sbmlsim.plot.Chart`. It needs numpy only and reads [pint](https://pint.readthedocs.io) quantities and [xarray](https://docs.xarray.dev) data arrays.

## The chart builder

`chart.plot(row, column, x=..., y=...)` adds a plot. Its methods add elements and return their id: `curve` (lines, markers, error bars), `band`, `area`, `bar`, `box`, `violin`, `histogram`, `heatmap`, `contour`, `text`, `arrow`, `rule`, `polygon`, `polygons`, `image` and `colorbar`. Data are sequences, numpy arrays, quantities or data arrays.

- **Axes**: `ChartAxis(label=..., unit=...)` converts quantities to its unit (default: that of the first quantity), takes a data array's `name` as label, and shows `<label> [<unit>]`, the unit in pint's short form (`short_unit`).
- **Saving**: `chart.save(path)` writes `.svg`, `.png` (`dpi=`, `threads=`) or `.json` (the spec), atomically; `chart.png(...)` returns PNG bytes. `threads` defaults to all CPUs, capped by `SBMLSIM_CORE_PNG_THREADS`; pass 1 in a process pool worker. The PNG is identical on any number of threads.

```python
import numpy as np

from sbmlsim_core.chart import Chart, ChartAxis

time = np.linspace(0, 24, 97)
chart = Chart(width=600, height=300, title="first order elimination")
plot = chart.plot(
    x=ChartAxis(label="time", unit="hr"), y=ChartAxis(label="plasma", unit="ng/ml")
)
for half_life in (2.0, 4.0, 8.0):
    plot.curve(time, 100 * 0.5 ** (time / half_life), label=f"t½ = {half_life:g} h")
plot.curve(
    [1, 4, 8, 12],
    [72.0, 50.5, 26.0, 13.2],
    yerr=[8.0, 6.0, 4.0, 2.0],
    line="none",
    marker="circle",
    color="black",
    label="data",
)
chart.save("elimination.svg")
chart.save("elimination.png", dpi=200)
chart.save("elimination.json")
```

![Output figure](images/chart/chart-01.svg)

### Colour bars, fonts and heat maps

- **Colour bars**: `plot.colorbar(scale, low, high, label=...)` stacks one right of the panel; `start`/`end` (0 to 1) crop the map, `ticks`/`tick_labels` set ticks, `categorical=True` draws one band per integer.
- **Legend swatches**: `chart.plot(legend_swatches={group: {...}})` styles a group's swatch with `curve` keywords.
- **Line breaks**: texts, titles, labels and tick labels break at `\n`.
- **Fonts**: `Chart(fonts=...)` takes sizes `title`, `label`, `tick`, `tick_y` (y axes and colour bars), `legend`, `plot_title` and weights `title_weight`, `label_weight`, `tick_weight`, `legend_weight` (`normal`/`bold`).
- **Colour maps**: matplotlib's sequential and diverging maps by name, any case (`Blues`, `RdBu`, `Blues_r`, ...), listed in `sbmlsim_core.COLOR_SCALES`.
- **Heat maps** place cells on categories, or between `x_edges`/`y_edges` on numeric axes; `cells="circle"` draws a disc per cell whose area is the magnitude of its value on the scale, in a light grid (as R's `corrplot`).
- **Axes and aspect**: `ChartAxis(line_visible=False)` hides an axis line; `chart.plot(aspect="equal")` equalizes x and y units.
- **Error caps and texts**: `error_cap=` is `capsize` in pixels; texts take `size` and `weight`.
- **Thin columns**: a panel is at least 20 pixels wide over its span, so a grid of many thin columns fits.

```python
import numpy as np

from sbmlsim_core.chart import Chart, ChartAxis

hidden = ChartAxis(label_visible=False, ticks_visible=False, line_visible=False)
chart = Chart(width=720, height=360, rows=2, columns=3, title="Zonation")
lobule = chart.plot(
    0, 0, title="lobule", x=hidden, y=hidden, aspect="equal", legend=False
)
angles = np.linspace(0, 2 * np.pi, 7)[:-1]
for radius, color, zone in [
    (1.0, "#fdae61", "periportal"),
    (0.5, "#d7191c", "pericentral"),
]:
    ring = np.column_stack([radius * np.cos(angles), radius * np.sin(angles)])
    lobule.polygon([ring], line="none", fill=color, fill_opacity=1.0, label=zone)

time = ChartAxis(label="time", unit="hr", min=0, max=10)
space_time = chart.plot(
    0,
    1,
    column_span=2,
    title="space-time",
    x=ChartAxis(min=0, max=10, ticks_visible=False),
    y=ChartAxis(label="position"),
    legend=False,
)
edges = np.array([0, 1, 2, 4, 6, 10])
position = np.linspace(0, 1, 5)
signal = np.exp(-(((edges[:-1] + edges[1:]) / 2 - 6 * position[:-1, None]) ** 2) / 8)
space_time.heatmap(None, None, signal, x_edges=edges, y_edges=position, scale="PuRd")
space_time.colorbar("PuRd", 0, 1, label="signal")

blank = ChartAxis(
    label_visible=False, ticks_visible=False, line_visible=False, min=0, max=1
)
note = chart.plot(1, 0, x=blank, y=blank, legend=False)
note.text(0.05, 0.7, "A  Circuit", size=16, weight="bold")
note.text(0.05, 0.3, "pump  ->  liver")

outflow = chart.plot(1, 1, column_span=2, x=time, y=ChartAxis(label="outflow"))
outflow.curve(
    [1, 2, 4, 6, 8],
    [0.4, 0.8, 0.9, 0.6, 0.3],
    yerr=[0.05, 0.1, 0.1, 0.05, 0.05],
    error_cap=4,
    marker="circle",
    label="measured",
)
chart
```

![Output figure](images/chart/chart-02.svg)

### Custom colour maps, ticks, markers and legends

- **Custom colour maps**: a scale is a name or `[(0.0, color), ..., (1.0, color)]` (`LinearSegmentedColormap.from_list`).
- **Colour bar marks and placement**: `marks` draw lines across a bar. `placement` is `"right"` (default), `"top"` (above its row; `length` as share of width, `thickness` in pixels) or `"inset"` (at a legend `loc`).
- **Ticks**: an axis takes `ticks` and `tick_labels`. Log axes tick at decades with minor ticks, or at 1, 2 and 5 below three decades; very large or small linear ticks get a multiplier, and ticks of a span short against their values an offset (`×10^{−8} + 1`), as in matplotlib.
- **Markers**: matplotlib's markers (`MARKERS`), half filled via `marker_fill_style` and `marker_fill_alt`; `error_width`, `box_width`.
- **Legends**: a plot takes `legend_title` and `legend_columns`; `Chart(legend_position="bottom", ...)` draws one legend of all plots below the grid.
- **Monospace and unit signs**: `family="monospace"` keeps padded columns aligned; unit signs (`mg⋅l⁻¹`, `±`) draw in every format.

```python
import numpy as np

import sbmlsim_core
from sbmlsim_core.chart import Chart, ChartAxis

stops = [(0.0, "#006d77"), (0.3, "#2a9d4b"), (0.6, "#74c69d"), (1.0, "#d8f3dc")]
factors = [0.1, 0.2, 0.5, 1.0, 2.0]
colors = sbmlsim_core.color_scale(stops, 0.1, 2.0, factors, log=True)
hours = np.linspace(0, 144, 145)
chart = Chart(
    width=760,
    height=300,
    columns=2,
    fonts={"label_weight": "bold", "plot_title": 12},
    legend_position="bottom",
    legend_columns=3,
    legend_title="renal function [-]",
)
time = ChartAxis(label="time", unit="hr", min=0, max=144, ticks=range(0, 145, 24))
plasma = chart.plot(0, 0, title="plasma", x=time, y=ChartAxis(label="HCTZ", unit="µM"))
urine = chart.plot(
    0, 1, title="urine", x=time, y=ChartAxis(label="HCTZ", unit="µM", scale="log")
)
for factor, color in zip(factors, colors, strict=True):
    ke = 0.12 * factor
    cp = 0.9 * 0.6 / (0.6 - ke) * (np.exp(-ke * hours) - np.exp(-0.6 * hours))
    width = 2.0 if factor == 1.0 else 1.5
    style = {"color": "black" if factor == 1.0 else color, "width": width}
    plasma.curve(hours, cp, label=f"{factor:g}", legend=f"{factor:g}", **style)
    urine.curve(hours, np.maximum(cp, 1e-4), legend=f"{factor:g}", **style)
plasma.curve(
    [12, 36, 72],
    [0.45, 0.2, 0.05],
    yerr=[0.05, 0.04, 0.02],
    error_width=1.5,
    line="none",
    marker="triangle_down",
    size=8,
    marker_fill_style="left",
    marker_fill_alt="white",
    color="black",
    label="Smith2001",
    legend="data",
)
plasma.colorbar(
    stops,
    0.1,
    2.0,
    log=True,
    label="renal function [-]",
    ticks=[0.1, 1, 2],
    tick_labels=["0.1\nsevere", "1\nnormal", "2"],
    marks=[1.0],
    placement="top",
    length=0.4,
)
chart
```

![Output figure](images/chart/chart-03.svg)

### Error bars, contours, arrows and insets

- **Asymmetric error bars**: `yerr=(low, high)` or `{"low": ..., "high": ...}`; a non-finite value omits that side.
- **Contours**: `plot.contour(x, y, values, levels, scale=..., labels=True)`; `filled=True` fills between levels. A scale takes `gamma` (`PowerNorm`).
- **Arrows**: `plot.arrow(x, y, x_from, y_from, text=...)` with an `open`, `filled` or no `head`, or a `body`.
- **Texts** take `rotation`, `baseline`, `box` and a corner `loc`; `_{...}` and `^{...}` are sub- and superscripts.
- **Axes coordinates and clipping**: curves, polygons, texts and arrows take `coordinates="axes"` (fractions of the panel) and `clip=False` (drawn over the whole figure).
- **Insets, frames and a top axis**: `chart.plot(inset=(host, (x, y, width, height)))`; `frame_color`, `frame_width`; `x2=ChartAxis(...)` adds a top x axis; `tick_label_color` (one or per tick).
- **Stacks and boxes**: bars and histograms stack on `base`; boxes take a median colour and whisker opacity. Also markers `octagon` and `tri_down`/`up`/`left`/`right`.
- **More legends**: a plot takes further `legends` (`title`, `loc`), `legend_anchor` (`bbox_to_anchor`) and `legend_tuples`. A chart takes figure `legends` and `row_titles`; fonts take `plot_title_weight`, `colorbar_label`, `legend_family`.
- **More colour bars**: `extend` adds end triangles, `rows` spans rows, `placement="strip"` runs along the panel top, `"panel"` replaces the panel.
- **`best`**: a legend at `best` goes where matplotlib puts it if that covers no data, else outside.

```python
import numpy as np

from sbmlsim_core.chart import Chart, ChartAxis

chart = Chart(
    width=760,
    height=560,
    rows=2,
    columns=2,
    fonts={"plot_title_weight": "normal"},
    legends=[{"groups": ["individuals"], "position": "right", "family": "monospace"}],
)
data = chart.plot(
    0,
    0,
    title="median and range",
    x=ChartAxis(label="time", unit="hr"),
    y=ChartAxis(label="C_{max}", unit="µM", scale="log"),
    legend_tuples=["individuals"],
)
data.curve(
    [1, 2, 4, 8],
    [2.0, 5.0, 3.0, 1.0],
    yerr=([0.8, 2.0, np.nan, 0.4], [1.0, 4.0, 2.0, 0.6]),
    error_cap=3,
    line="none",
    marker="octagon",
    size=8,
    label="median",
)
for k, marker in enumerate(["tri_down", "square"]):
    data.curve(
        [1, 2, 4, 8],
        np.array([2.4, 6.0, 3.3, 1.2]) * (1 + 0.2 * k),
        line="none",
        marker=marker,
        color="grey",
        label="ID 1, 2",
        legend="individuals",
    )
data.arrow(4, 2.8, 5.6, 1.4, text="dose 2", head="open", width=1)

x = np.linspace(-3, 3, 31)
y = np.linspace(-2, 2, 21)
values = np.exp(-np.add.outer((y - 0.5) ** 2, (x - 1) ** 2))
values -= 0.8 * np.exp(-np.add.outer((y + 0.5) ** 2, (x + 1) ** 2))
levels = [-0.6, -0.4, -0.2, 0.0, 0.2, 0.4, 0.6, 0.8]
lines = chart.plot(0, 1, title="contours", legend=False)
lines.contour(x, y, values, levels, scale="viridis", labels=True, label_size=9)
bands = chart.plot(1, 0, title="filled", legend=False)
bands.contour(x, y, values, np.linspace(-0.8, 1.0, 10), filled=True, scale="RdBu_r")
bands.colorbar("RdBu_r", -0.8, 1.0, extend="both", label="value")
inset = chart.plot(inset=(bands, (0.64, 0.1, 0.33, 0.3)), legend=False)
inset.curve(x, values[10], color="black", width=1)

fat = chart.plot(
    1,
    1,
    title="stacked",
    x=ChartAxis(scale="category", categories=["periportal", "midzonal", "pericentral"]),
    y=ChartAxis(label="fraction", min=0, max=1),
    frame_color="tab:orange",
    frame_width=2,
)
fat.bar(["periportal", "midzonal", "pericentral"], [0.2, 0.3, 0.5], label="lipid")
fat.bar(
    ["periportal", "midzonal", "pericentral"],
    [0.4, 0.3, 0.2],
    base=[0.2, 0.3, 0.5],
    label="water",
)
fat.text(None, None, "n = 12", loc="upper left")
chart
```

![Output figure](images/chart/chart-04.svg)

### Images, drawing order and edges

- **Images**: `plot.image(image, (x0, x1, y0, y1))` draws a raster image (PNG bytes, base64 or an RGB(A) array; `sbmlsim_core.image_png`) under the other elements, like `imshow`.
- **Drawing order**: every element takes `z` (`zorder`).
- **Edges**: bars and histograms take `edge_color` and `edge_width`, and bars `error_color` for their error bars. A box takes `median_opacity`.
- **Legend placement and fonts**: figure legends take `position="top"` or a `column`; legends take `size`, `weight`, `frame` (plot: `legend_size`, `legend_weight`, `legend_family`, `legend_frame`); a `legend_anchor` outside the panel reserves room.
- **Colour bars below a row**: `placement="bottom"`, `tick_side`. Fonts take `colorbar_tick`, `colorbar_label_weight`; axes `tick_weight`, `label_size`.

```python
import numpy as np

from sbmlsim_core.chart import Chart, ChartAxis

chart = Chart(
    width=760,
    height=560,
    rows=2,
    columns=2,
    fonts={"colorbar_tick": 9, "colorbar_label_weight": "bold"},
    legends=[
        {"groups": ["low", "high"], "position": "top", "columns": 2, "frame": False},
        {"groups": ["survivors"], "position": "bottom", "column": 1},
    ],
)
rows, columns = np.mgrid[0:32, 0:48]
curve = 28 - 22 * (1 - np.exp(-columns / 10))
page = np.where(np.abs(rows - curve) <= 1, 0.15, 0.97)
scan = np.repeat(page[:, :, None], 3, axis=2)
study = chart.plot(
    0,
    0,
    title="a scan under its data",
    x=ChartAxis(label="time", unit="hr", tick_weight="bold"),
    y=ChartAxis(label="concentration", unit="µM", label_size=11),
    aspect="equal",
    legend_frame=False,
    legend_size=9,
)
study.image(scan, (0, 24, 0, 16), opacity=0.8)
hours = np.arange(1, 24, 2.0)
study.curve(
    hours,
    16 - (28 - 22 * (1 - np.exp(-(2 * hours - 0.5) / 10)) + 0.5) / 2,
    line="none",
    marker="circle",
    size=5,
    label="digitized",
)

stack = chart.plot(0, 1, title="edges", y=ChartAxis(label="count", max=9))
stack.bar(
    [0, 1, 2, 3],
    [3, 4, 2, 5],
    edge_color="white",
    edge_width=1.5,
    label="low",
    legend="low",
)
stack.bar(
    [0, 1, 2, 3],
    [2, 1, 3, 1],
    base=[3, 4, 2, 5],
    edge_color="white",
    edge_width=1.5,
    label="high",
    legend="high",
)
stack.histogram(
    [4, 4.5, 5, 5.5, 6],
    [2, 5, 4, 1],
    color="white",
    edge_color="black",
    label="survivors",
    legend="survivors",
)

doses = chart.plot(
    1, 0, column_span=2, title="a bar below the grid", x=ChartAxis(label="dose")
)
doses.heatmap(
    None,
    None,
    [[1, 3, 5, 7], [4, 6, 9, 12]],
    x_edges=[0, 1, 2, 3, 4],
    y_edges=[50, 70, 90],
    scale="viridis",
)
doses.colorbar("viridis", 0, 12, placement="bottom", length=0.5, label="AUC [mg h/l]")
chart
```

![Output figure](images/chart/chart-05.svg)

### Medians of bands

`median_z` draws a band's median at its own drawing order while the area keeps `z`, so overlapping areas stay beneath every median. The band stays one element.

```python
import numpy as np

from sbmlsim_core.chart import Chart, ChartAxis

time = np.linspace(0, 12, 49)
chart = Chart(width=440, height=300)
plot = chart.plot(
    x=ChartAxis(label="time", unit="h"), y=ChartAxis(label="concentration", unit="mg/l")
)
for dose, cv, color in ((10, 0.45, "tab:blue"), (16, 0.35, "tab:orange")):
    median = dose * 1.2 / 0.85 * (np.exp(-0.35 * time) - np.exp(-1.2 * time))
    spread = np.exp(1.645 * cv)
    plot.band(
        time,
        median / spread,
        median * spread,
        median=median,
        color=color,
        fill_opacity=0.3,
        label=f"{dose} mg",
        z=-0.5,  # the areas beneath every line
        median_z=0,  # the medians over the areas, with the lines
    )
plot.curve(
    [0.5, 1, 2, 3, 4, 6, 8, 10, 12],
    [4.8, 8.1, 7.8, 5.6, 4.4, 2.4, 1.0, 0.6, 0.3],
    marker="circle",
    line="dashed",
    width=1.5,
    marker_edge="white",
    color="tab:green",
    label="13 mg data",
)
```

![Output figure](images/chart/chart-06.svg)

### Polygons coloured by value

`plot.polygons(rings, values, ids=...)` fills polygon `k` (rings `rings[k]`, a ring inside another is a hole) with the colour a colour bar of the same scale shows for `values[k]`.

- A non-finite value is drawn in `missing` (light grey by default).
- A scale of one value (`low` equal to `high`) gives every polygon the middle colour and the colour bar one tick.
- A click on a polygon of a `pickable` element names its id (see [JavaScript](javascript.md#draw-a-figure)).

```python
import numpy as np

from sbmlsim_core.chart import Chart, ChartAxis


def hexagon(x, y):
    """The corners of a hexagon of the circumradius 1 around (x, y)."""
    angles = np.pi / 3 * np.arange(6) + np.pi / 6
    return np.column_stack([x + np.cos(angles), y + np.sin(angles)])


centres = [
    (column * np.sqrt(3) + row % 2 * np.sqrt(3) / 2, 1.5 * row)
    for row in range(3)
    for column in range(4)
]
rings = [[hexagon(x, y)] for x, y in centres]
ids = [f"cell {k + 1}" for k in range(len(rings))]
atp = np.linspace(0.6, 2.8, len(rings))
atp[6] = np.nan  # a cell without a value

chart = Chart(width=640, height=280, columns=2)
bare = dict(label_visible=False, ticks_visible=False, line_visible=False)
for column, (title, values) in enumerate(
    [("ATP", atp), ("ATP at the start", np.full(len(rings), 2.5))]
):
    plot = chart.plot(
        title=title,
        column=column,
        x=ChartAxis(min=-1.2, max=6.7, **bare),
        y=ChartAxis(min=-1.2, max=4.2, **bare),
        aspect="equal",
    )
    low, high = np.nanmin(values), np.nanmax(values)
    plot.polygons(
        rings, values, ids=ids, low=low, high=high, stroke="white", stroke_width=1
    )
    plot.colorbar("viridis", low, high, label="ATP [mM]")
```

![Output figure](images/chart/chart-07.svg)

### Formats

SVG is the default format, and a chart that ends a notebook cell shows as its SVG. PNG stores its `dpi`.

- **JSON** is the `figure/1` spec, `chart.spec()` as a dictionary, written compactly by `chart.to_json()` and `chart.save("*.json")`; numbers read back exactly. `sbmlsim_core.render_svg` and the JavaScript host draw it.
- **Encoded columns**: a column of a curve, band or area of at least 64 values (`DENSE_COLUMN_LENGTH`) is stored as `{"f64": "<base64>"}` ([Encoded columns](plot.md#encoded-columns)); `plain_spec` and `column_values` decode.
- **Gaps**: non-finite values, and non-positive ones on log axes, are gaps.

```python
import json

from sbmlsim_core.chart import Chart, column_values, plain_spec

lines = Chart()
lines.plot().curve(range(100), [k / 3 for k in range(100)])
saved = json.loads(lines.to_json())
assert plain_spec(saved) == lines.spec()
y = column_values(saved["plots"][0]["elements"][0]["y"])  # numpy, a gap NaN
```

### Room for tick labels

Margins follow tick label widths, so axes move between frames. `ChartAxis(tick_label_room=48)` reserves room for a 48-pixel label, keeping the panel fixed:

- The margin is never less than the room, even without ticks; an x axis reserves half of it right of the panel.
- A wider label grows the margin, so size the room for the widest label, e.g. `sbmlsim_core.text_width("-0.0025", 11)`.
- On the left axis the room may exceed the exact margin by up to 4 px (`sbmlsim_core.figure_geometry` gives it).

## Drawings

A chart can draw a technical drawing, schematic or map:

- **`Chart(drawing=True)`** has no paper and is cropped to its panels; a plot with hidden axes from 0 to the width and height draws at one pixel per unit.
- **`currentColor`** is the text colour of the page (PNG: `#1b1f24`).
- **`with plot.group(id):`** puts the block's elements in one SVG group, `<g class="sbmlsim-group" data-element="<id>">`, a region [sbmlsim-web](https://github.com/matthiaskoenig/sbmlsim-web) can open. Its elements keep their ids, legends and picks.

```python
import numpy as np

from sbmlsim_core.chart import CURRENT_COLOR, Chart, ChartAxis


def drawn_axis(length):
    """An axis from 0 to a length in pixels which draws nothing."""
    return ChartAxis(
        min=0, max=length, label_visible=False, ticks_visible=False, line_visible=False
    )


ink = CURRENT_COLOR
chart = Chart(width=360, height=150, drawing=True, thinning=None)
setup = chart.plot(x=drawn_axis(360), y=drawn_axis(150), legend=False)
setup.curve([85, 147], [75, 75], id="tube-in", color=ink, width=3)
setup.curve([203, 265], [75, 75], id="tube-out", color=ink, width=3)
with setup.group("reservoir"):
    setup.polygon(
        [[(25, 30), (85, 30), (85, 115), (25, 115)]],
        id="reservoir-shape",
        color=ink,
        fill=ink,
        fill_opacity=0.12,
    )
    setup.text(
        55, 132, "reservoir", id="reservoir-label", color=ink, size=13, anchor="middle"
    )
with setup.group("pump"):
    circle = [
        (175 + 28 * np.cos(a), 75 + 28 * np.sin(a))
        for a in np.linspace(0, 2 * np.pi, 48, endpoint=False)
    ]
    setup.polygon([circle], id="pump-shape", color=ink, fill=ink, fill_opacity=0.12)
    setup.text(175, 122, "pump", id="pump-label", color=ink, size=13, anchor="middle")
with setup.group("oxygenator"):
    setup.polygon(
        [[(265, 45), (335, 45), (335, 105), (265, 105)]],
        id="oxygenator-shape",
        color=ink,
        fill=ink,
        fill_opacity=0.12,
    )
    setup.text(
        300,
        122,
        "oxygenator",
        id="oxygenator-label",
        color=ink,
        size=13,
        anchor="middle",
    )
chart.save("setup.svg")
```

![Output figure](images/chart/chart-08.svg){ .chart-drawing }

## Quantities and data arrays

Quantities and data arrays are read by duck typing:

- A **quantity** has `to(unit)`, `magnitude`, `units` and converts with its own registry; a wrong dimension raises its `DimensionalityError`.
- A **data array** has `values`, `dims` and `attrs`, its unit in `attrs["units"]`. Another unit converts with `pint.get_application_registry()` (`ValueError` without pint); on an axis of its unit or without unit it is used as is.
- An axis unit unknown to the quantity's registry is shown as given and takes no quantity.

```python
import pint

ureg = pint.UnitRegistry()
glucose = Chart(width=400, height=260)
plot = glucose.plot(x=ChartAxis(label="time", unit="hr"), y=ChartAxis(label="glucose"))
plot.curve(
    ureg.Quantity([0, 30, 60, 120], "min"), ureg.Quantity([5.0, 8.2, 7.1, 5.6], "mM")
)
plot.spec()["y"]["unit"]  # "mM", the unit of the first quantity
```

`short_unit` writes pint's `f"{unit:~P}"` without pint (`milligram / kilogram / day` -> `mg/d/kg`, `m**2` -> `m²`); a unit it does not read is shown as given.

## Colours

Colours take matplotlib's names without matplotlib (`sbmlsim_core.chart.colors`): CSS, `k`, `tab:red`, `xkcd:sky blue`, `C0`-`C9`, hex with alpha, `"0.4"` and float tuples. The spec holds `#rrggbb` (`normalize_color`); alpha multiplies the opacity. `currentColor` is kept (see [Drawings](#drawings)). `marker_fill="none"` draws a hollow marker.

## Thinning

`Chart.spec`, and so the JSON and SVG, thins curves, bands and areas with Ramer-Douglas-Peucker in panel coordinates (`sbmlsim_core.chart.thinning`): a point is dropped only within `THIN_TOLERANCE` (1e-4 of the axis span) of the line without it. Ends, gaps, extremes and curves with markers or error bars are kept. `Chart(thinning=None)` keeps every point, `thinning=1e-3` thins more.
