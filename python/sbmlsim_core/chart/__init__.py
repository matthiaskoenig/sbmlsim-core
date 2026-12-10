"""The chart builder of the figure contract `figure/1`, drawn by the renderer of the package.

A `Chart` is a figure of plots in a grid, `ChartPlot`s with the axes `ChartAxis`,
whose elements (curves, bands, bars, box plots, heat maps, ...) its methods add;
`Chart.spec` is its `figure/1` spec, `Chart.svg`, `Chart.png` and `Chart.save`
draw it with `sbmlsim_core.render_svg` and `render_png`:

    from sbmlsim_core.chart import Chart, ChartAxis

    chart = Chart(title="decay")
    plot = chart.plot(x=ChartAxis(label="time", unit="hr"), y=ChartAxis(label="A"))
    plot.curve([0, 1, 2], [1.0, 0.5, 0.25], label="A")
    chart.save("decay.svg")

The package needs numpy only: quantities of pint and data arrays of xarray are
read when given, by duck typing (`sbmlsim_core.chart.units`), and neither is
imported by the chart. The colours are those of matplotlib, read without it
(`sbmlsim_core.chart.colors`), the lines of a chart are thinned to the
points which can be seen (`sbmlsim_core.chart.thinning`), and the JSON holds
their long columns as the base64 of their doubles
(`sbmlsim_core.chart.columns`).
"""

from sbmlsim_core.chart.builder import (
    BAND_OPACITY,
    DEFAULT_DPI,
    FIGURE_CONTRACT,
    LEGEND_LOCS,
    MARKERS,
    SAVE_SUFFIXES,
    Aspect,
    AxisName,
    Baseline,
    Chart,
    ChartAxis,
    ChartPlot,
    ColorMap,
    Coordinates,
    Errors,
    Extend,
    FillStyle,
    Interpolation,
    LineType,
    Origin,
    Placement,
    TickSide,
    Values,
    Weight,
    axis_label,
    legend_loc_spec,
)
from sbmlsim_core.chart.colors import CURRENT_COLOR, CYCLE, color_alpha, normalize_color
from sbmlsim_core.chart.columns import (
    DENSE_COLUMN_LENGTH,
    column_values,
    encode_column,
    is_encoded_column,
    plain_spec,
)
from sbmlsim_core.chart.thinning import THIN_TOLERANCE, thin_elements
from sbmlsim_core.chart.units import short_unit

__all__ = [
    "BAND_OPACITY",
    "CURRENT_COLOR",
    "CYCLE",
    "DEFAULT_DPI",
    "DENSE_COLUMN_LENGTH",
    "FIGURE_CONTRACT",
    "LEGEND_LOCS",
    "MARKERS",
    "SAVE_SUFFIXES",
    "THIN_TOLERANCE",
    "Aspect",
    "AxisName",
    "Baseline",
    "Chart",
    "ChartAxis",
    "ChartPlot",
    "ColorMap",
    "Coordinates",
    "Errors",
    "Extend",
    "FillStyle",
    "Interpolation",
    "LineType",
    "Origin",
    "Placement",
    "TickSide",
    "Values",
    "Weight",
    "axis_label",
    "color_alpha",
    "column_values",
    "encode_column",
    "is_encoded_column",
    "legend_loc_spec",
    "normalize_color",
    "plain_spec",
    "short_unit",
    "thin_elements",
]
