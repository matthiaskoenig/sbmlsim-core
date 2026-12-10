# Figures

`sbmlsim-plot` renders the figures of sbmlsim. One JSON spec, `figure/1`, is drawn to a static SVG or PNG by the python package and to the same SVG inside a web page by `plot.wasm`, so a figure in a report and in an interactive panel is one drawing. The renderer computes the same bits on every target (its transcendental functions come from `libm`), so the SVG of the wasm module is byte for byte the SVG of the native renderer; `crates/plot-wasm/check_golden.mjs` runs the module in Node against the golden files of the crate.

Besides the drawing, the crate answers two questions a page needs: the geometry of the figure (the size it is drawn at and, in pixels, where the panels, their scales and the legend entries are) and the data point under a pointer (`pick`). A figure is prepared once for pointer moves, so a pick costs about 0.1 ms.

A minimal spec:

```json
{
  "contract": "figure/1",
  "width": 480,
  "height": 320,
  "grid": {"rows": 1, "columns": 1},
  "plots": [{
    "id": "main",
    "row": 0,
    "column": 0,
    "x": {"label": "time", "unit": "h"},
    "y": {"label": "concentration", "unit": "mM"},
    "elements": [{
      "id": "c",
      "kind": "curve",
      "label": "C",
      "x": [0, 1, 2, 3],
      "y": [0.0, 1.0, null, 0.5]
    }]
  }]
}
```

## The contract figure/1

The contract id is `figure/1` (`FIGURE_CONTRACT` in python, `sbmlsim_plot::FIGURE_CONTRACT` in Rust).

- Every object refuses unknown fields, every name is snake case, and a field with a default may be absent.
- **Gaps**: in every numeric data array, JSON `null` is a gap, a value which is not there. It breaks a line and leaves out a marker or a bar. A value the renderer cannot draw is written back as `null`. Such an array, a column of an element, may also be written as the base64 of its doubles, see [Encoded columns](#encoded-columns).
- **Log axes**: a value which is not positive is a gap as well, as matplotlib masks it: it breaks a line and a band, has no marker and no error bars, and takes no part in the limits of the axis. An error bar end which is not positive (of a positive value) is drawn to the lower end of the axis, without a cap.
- **No NaN**: `NaN` and `Infinity` are not JSON. Python's `json.dumps` writes them for `float("nan")` unless given `allow_nan=False`; the renderer refuses them with the path of the value and a message that a gap is written as `null` (`None` in python).
- **Colors** are the text `#rrggbb` or `currentColor`, the text color of the page the SVG is placed in (every color but the stops of a color scale, see [Drawings](#drawings)).

### Figure

| field | type | default | meaning |
|---|---|---|---|
| `contract` | text | required | must be `figure/1` |
| `width`, `height` | number | required | size of the figure in pixels, positive and at most 16384; legends and the least panel size can grow the figure, see [Layout](#layout) |
| `title` | text | none | title above all plots |
| `fonts` | Fonts | see below | font sizes and weights |
| `grid` | Grid | required | the grid the plots are placed in |
| `legend` | LegendSettings | see below | legend settings of the figure |
| `legends` | list of FigureLegend | none | further legends of the figure, outside the grid, see [Legends](#legends) |
| `row_titles` | list of text | none | one title per row (an empty one for none), centred above the panels of the row in the size and weight of the plot titles; the room above the row grows by 1.5 plot title sizes |
| `drawing` | boolean | false | the figure is a drawing: no paper, cropped to the panels of its plots, which span `width` and `height`, see [Drawings](#drawings) |
| `plots` | list of Plot | required | the plots |

`Fonts` holds sizes in points (each positive) and weights (`normal` or `bold`):

| field | default | applies to |
|---|---|---|
| `title` | 16 | the figure title |
| `label` | 13 | the axis titles; the plot titles and color bar labels without their own size |
| `tick` | 11 | the tick labels; only those of the x axes when `tick_y` is set |
| `tick_y` | `tick` | the tick labels of the y axes and the color bars |
| `legend` | 11 | the legend labels |
| `plot_title` | `label` | the plot titles |
| `colorbar_label` | `label` | the color bar labels |
| `colorbar_tick` | `tick_y`, else `tick` | the color bar tick labels |
| `title_weight` | `bold` | the figure title and the plot titles |
| `plot_title_weight` | `title_weight` | the plot titles |
| `label_weight` | `normal` | the axis titles and the color bar labels |
| `colorbar_label_weight` | `label_weight` | the color bar labels |
| `tick_weight` | `normal` | every tick label |
| `legend_weight` | `normal` | the legend labels |
| `legend_family` | `sans` | the font family of every legend, `sans` or `monospace` |

A bold text is measured with the advances of Inter Bold and drawn with `font-weight="bold"`, so bold tick and legend labels get the room of their bold width.

`Grid` has `rows` and `columns` (required, from 1 to 64) and `wspace` and `hspace` (0.3), the space between plots as a fraction of a plot, not negative. The panel of a plot is at least 20 pixels wide and high over its span: a grid of 32 columns with `wspace` 1.2 fills its figure as long as each plot spans a few columns. Only a grid whose plots cannot get that least panel grows the figure.

`LegendSettings`:

| field | default | meaning |
|---|---|---|
| `scope` | `plot` | `plot` (a legend per plot) or `row` (one legend per row of the grid) |
| `position` | `inside` | `inside`, `outside` (right of the plot or row) or `bottom` (one legend below the grid) |
| `loc` | `best` | where a legend inside goes: `best` or a location of matplotlib's `loc`: `upper_right`, `upper_left`, `lower_left`, `lower_right`, `right`, `center_left`, `center_right`, `lower_center`, `upper_center`, `center` |
| `columns` | as many as fit in one row | the columns of the `bottom` legend, at least 1 |
| `title` | none | the title of the `bottom` legend |

### Plot

| field | type | default | meaning |
|---|---|---|---|
| `id` | text | required | id of the plot, unique |
| `row`, `column` | integer | required | top left cell of the grid, from 0 |
| `row_span`, `column_span` | integer | 1 | cells it spans, within the grid |
| `title` | text | none | title of the plot |
| `x`, `y` | Axis | required | the x axis and the left y axis |
| `y2` | Axis | none | the right y axis, which elements select with `axis: "y2"` |
| `x2` | Axis | none | a second x axis on top of the panel with its own ticks and labels (matplotlib's `twiny`), linear or log, its limits its `min` and `max`, else those of `x`; no element is drawn against it, and the plot title goes above it |
| `legend` | boolean | true | whether the plot has a legend |
| `legend_loc` | text | none | where the legend goes inside the panel, a location of `LegendSettings.loc`; absent, the `loc` of the figure; a row legend inside takes the one of its host plot |
| `legend_title` | text | none | the title of the legend, drawn above its entries (matplotlib's `ax.legend(title=...)`); a row legend takes the first of its row |
| `legend_columns` | integer | 1 | the columns of the legend, at least 1, filled top down, then left to right (matplotlib's `ncol`), each as wide as its widest label and two font sizes apart; inside or outside; a row legend takes the first of its row; `best` and the room of the legend use its column layout |
| `legend_anchor` | `[x, y]` | none | anchors the legend at this point, in fractions of the panel, by its `legend_loc` (`upper_right` without one), half a legend font size off the point (matplotlib's `bbox_to_anchor` with `loc`). An anchor inside the panel takes no room; one below 0 or above 1 reserves the room of the part of the legend beyond the panel on that side (the plots beside it move over, as in matplotlib's constrained layout), and the figure grows when the legend would still reach out of it |
| `legend_size`, `legend_weight`, `legend_family` | number, weight, family | the fonts | the font size, label weight and family of the legend; a row legend takes the first of its row |
| `legend_frame` | boolean | true | whether the legend has a frame and a background (matplotlib's `frameon`); a row legend has none when a plot of its row has none; the swatches keep their size |
| `legends` | list of PlotLegend | none | further legends in the panel, see [Legends](#legends) |
| `legend_tuples` | list of text | none | legend groups whose swatch draws the markers of all their elements side by side (matplotlib's `HandlerTuple`) |
| `colorbar` | ColorBar | none | a color bar |
| `colorbars` | list of ColorBar | none | several color bars, stacked right of the panel in their order, each with its own label; refused together with `colorbar` |
| `declared_legends` | list of list of text | none | the legends the plot may show in some state of a page, each a list of entry labels: the legend takes the room of the largest, so the plot and the figure keep their size when entries come and go; a label without an element is not drawn. Absent, the legend takes the room of the entries drawn |
| `legend_swatches` | map of text to Style | none | the swatch of a legend group, drawn with this style (as the kind of the element of its entry) instead of the style of that element, or of the neutral color of a group of elements of different colors; a style without `color` takes the color of the entry; every key must be a legend group of the plot. E.g. the lines of a scan in one group, shown with the middle color of their map. Without one, the swatch of a group of a band and a curve draws the band behind the line and marker of the curve (matplotlib's legend of a tuple of handles) |
| `aspect` | `equal` or number | none | the aspect of the panel: `equal`, one unit of y as long as one unit of x, or a positive number, one unit of y that many times as long (matplotlib's `set_aspect` with `adjustable="datalim"`), on the coordinates of the axes (a decade on a log axis, a category on a category axis). The panel keeps its size, and the limits of the axis whose units would be longer are widened about their middle, given `min` and `max` included. A regular hexagon of a lobule needs `aspect: "equal"` and no measure of the panel. Absent, the axes take their limits independently |
| `frame` | `{color, width}` | none | draws all four sides of the panel instead of the axis lines (matplotlib's spines), in `color` (the color of the axis lines without one) and `width` (1) |
| `inset` | `{plot, x, y, width, height}` | none | puts the plot into the panel of the plot `plot`, at `x`, `y`, `width`, `height` in fractions of that panel from its lower left corner (matplotlib's `ax.inset_axes`), see below |
| `legend_order` | list of text | none | the order of the legend entries as legend groups: the listed groups first in this order, the others after them in the order their elements first appear; a listed group without elements is ignored, a group listed twice is refused. It lets a writer draw elements under others and still list them last. A row legend orders its merged entries by the `legend_order` of its plots: the groups any of them lists first, in the order of the first plot which lists them, the others after them in the order they first appear |
| `elements` | list of Element | required | what the plot draws, in the order of drawing |

An **inset plot** is drawn with its own axes, ticks, labels and legend (always inside its panel) over its host, its panel white and its canvas without background. It takes no room of the grid, has the row and column of its host and spans 1. The host comes before it in `plots` and is no inset itself. A legend of the host at `best` goes around it.

### Axis

| field | type | default | meaning |
|---|---|---|---|
| `label` | text | none | label of the axis |
| `unit` | text | none | unit shown with the label |
| `scale` | `linear`, `log`, `category` | `linear` | the scale; a category axis puts its categories at the positions 0, 1, ... |
| `categories` | list of text | none | names of the categories, required for a category axis and refused for another |
| `min`, `max` | number | none | exact ends of the axis, `max` above `min`, positive on a log axis |
| `frame` | Range (`low`, `high`) | none | values the axis must hold, with the margins applied (where `min` and `max` are the ends themselves); `low` positive on a log axis |
| `max_decades` | number | 6 | the decades shown below the largest value of a log axis, positive, so the tiny first values of an integration do not stretch it; data within these decades keep their limits |
| `reverse` | boolean | false | reversed direction |
| `grid` | boolean | false | grid lines |
| `label_visible` | boolean | true | whether the label is shown |
| `ticks_visible` | boolean | true | whether the tick labels are shown, and the tick marks without `tick_marks_visible` |
| `tick_marks_visible` | boolean | none | whether the tick marks are shown, independent of the labels; absent, the marks follow `ticks_visible` |
| `line_visible` | boolean | true | whether the axis line is shown; a plot without axes, e.g. a map of a lobule, hides both |
| `tick_rotation` | number | 0 | rotation of the tick labels in degrees |
| `ticks` | list of number | none | the tick values instead of the computed ones (matplotlib's `set_xticks`), e.g. every 24 hours of a time axis; finite, positive on a log axis, refused on a category axis. A tick outside of the limits is not drawn, and the ticks do not change the limits |
| `tick_labels` | list of text | none | the labels of `ticks`, one per tick, which needs `ticks`; absent, the numbers of the ticks |
| `tick_label_color` | color or list of color | none | one color for all tick labels, or one per tick of `ticks` or per category |
| `tick_weight` | `normal`, `bold` | `fonts.tick_weight` | the weight of the tick labels |
| `label_size` | number | `fonts.label` | the size of the axis title, positive, e.g. an inset with titles of 11 |
| `tick_label_room` | number | none | the room in pixels kept for the tick labels, finite and not negative, see below. Absent, the margin is that of the tick labels drawn |

`tick_label_room` keeps the plot area at the same pixels while the tick labels change, e.g. across the frames of an animation (`0.0012`, then `-0.0025`) or before any ticks exist:

- The axis is laid out as if it had, next to its own labels, a one-line label of this width at its tick font, rotated by `tick_rotation`. The tick label margin is never less than that, also without ticks and with the labels or marks hidden. An x axis reserves half of it right of the panel, where its last label reaches.
- The room includes the band the layout keeps around a label on the left and bottom axes: the tick mark, its padding, the unrotated label and 4 px past it.
- Labels are drawn as usual. A label wider than the room grows the margin, so pick the width of the widest label the axis will show, `text_width` at the tick font.
- On the bottom, top and right axes the room is exactly the margin of such a label. The left axis estimates a label from its characters, which `text_width` never undercuts for labels of digits, so there the room may reserve up to 4 px more. The exact margin of a label is the left of the panel with it minus the left without ticks, from the geometry of the figure (`figure_geometry` in python, `geometry` of the renderer in JavaScript).

### Ticks

- **Lines and scripts**: a tick label (of an axis or a color bar) may hold `\n`. The lines of a bottom axis label stack down from the tick; those of a left or right axis or a vertical bar are centred on the tick; the axis takes the room of the widest line and of all lines (`"0\nfasted"`). `^{...}` is a superscript, drawn at 0.7 of the label size, raised by 0.4 of it with `dy`, and measured so.
- **Computed labels** follow matplotlib:
    - A log axis writes its labels plainly (`0.01`, `0.1`, `1`, `10`, `100`), unless a labelled tick reaches 1e5 or lies below 1e-3; then every label carries its power of ten, `m×10^{n}` and the decades `10^{n}` (`10^{−4}`, `2×10^{−4}`, the minus of an exponent U+2212). No label is an arbitrary mantissa such as `1.17×10^{2}`.
    - A linear axis whose largest tick is at least 1e6 or below 1e-4 (matplotlib's `axes.formatter.limits` of -5 and 6) writes its ticks divided by the power of ten of that tick and the multiplier `×10^{n}` at the end of the axis, as matplotlib's offset text: right aligned below the tick labels of the bottom axis, left aligned above the panel for the left axis and right aligned above it for the right one (the room above the panel grows by a line of the tick size), in a group of the class `sbmlsim-axis-multiplier`.
    - A color bar writes every label with its power (`2×10^{6}`).
- **Log tick positions** are round values:
    - With three decades or more inside the limits, at the decades; every `stride` decades when more decades than the tick space allows (matplotlib's `LogLocator` of 3.11: three tick label sizes per tick along x, two along y, at most 9). Minor ticks at 2 to 9 of every decade when the major ticks are every decade and fewer than ten. Only the decades are labelled.
    - With fewer decades, a ladder: 1, 2 and 5 of every decade when from three up to as many as the axis has room for (its ticks as a linear axis) lie inside; else 1 and 3 when more lie inside (the decades when even these are too many), and 1, 2, 3 and 5 when fewer. The ladder values are the major ticks and labelled; the other integers of their decades are the minor ticks.
    - A span too short for a ladder (less than about a factor of 2.5, e.g. `114` to `117`) takes the round ticks and labels of a linear axis.
- **Minor ticks** are shorter (2/3.5 of a tick) and thinner (0.75 pixels), in a group `sbmlsim-ticks`. Grid lines are at the major ticks. Given `ticks` are the major ticks, with the minor ticks drawn beside them.

### Limits

- **A linear axis of values that are not negative starts at 0**: when every value drawn against a linear y axis (left or right) is 0 or above, counting the values of curves, bands, areas, bars, histograms, rules, texts and arrows but not the ends of error bars, the lower limit the axis derives is never below 0 (instead of a margin of 5 % below the smallest value). A value below 0 by no more than `1e-6` of the largest magnitude counts as 0, which is what an integrator leaves of a quantity which starts at or decays to 0. So a curve starting at 0, e.g. a concentration after a dose, starts on the lower edge of the panel. A `min` of the axis wins, an axis whose margin stays above 0 keeps it, and a log axis is unaffected. A plot with a box, a violin, a polygon, polygons, a heatmap, contours or an image on that axis keeps the margin, since the lower edge would hide their outlines at 0.
- **Error bars beyond a limit** of a linear axis are cut at that limit without a cap, as an end a log axis cannot show is drawn to its lower limit; an error bar with both ends beyond one limit is not drawn. With the floor above, an error bar reaching below 0 is cut at the lower edge of the panel.
- **Markers at an edge are drawn whole**: a marker whose point lies inside the panel or on its edge and which reaches past the edge (a point at 0 on an axis starting at 0, a point at a given end of the x axis) is drawn whole with its edge, as matplotlib's `clip_on=False`. The plot group (`charton-plot`) of such a plot is clipped to the panel widened by the reach of its markers (half the diagonal of a square of the marker size, plus the edge width), every other layer to the panel itself (the clip `<prefix>-clip-panel`), so curves, bands and error bars are still cut at the panel. A marker whose point lies beyond the y axis is not drawn, as one beyond the x axis is not.

### Element

An element is one flat object with the common fields and the fields of its `kind`; a field of another kind is refused.

| common field | type | default | meaning |
|---|---|---|---|
| `id` | text | required | unique within the figure |
| `kind` | text | required | one of the kinds below |
| `label` | text | none | label in the legend |
| `legend` | text | none | the legend group; absent, the id when a label is set, else the element is in no legend. Elements of one group share one legend entry, which a page toggles them by |
| `axis` | `y` or `y2` | `y` | the y axis it is drawn against; `y2` needs the `y2` axis of the plot |
| `style` | Style | see below | the style |
| `z` | number | 0 (-1 for an image) | the drawing order, finite, see [Drawing order](#drawing-order) |
| `coordinates` | `data` or `axes` | `data` | of a curve, a polygon, a text and an arrow: `axes` positions are fractions of the panel (matplotlib's `transform=ax.transAxes`) and put nothing on the axes |
| `clip` | boolean | true | of a curve, a polygon, a text and an arrow: with `false` the element is drawn after the panel over the whole figure, in a group of the class `sbmlsim-unclipped`, e.g. the slashes of a broken axis or a text at the edge of a panel |
| `group` | text | none | the group of the element in the drawing, see [Drawings](#drawings) |

| kind | fields (default) | draws |
|---|---|---|
| `curve` | `x`, `y`, optional `xerr`, `yerr`, `error_cap` (0), `error_width` (1) | a line and/or markers with error bars, all of the length of `x`, see [Error bars](#error-bars) |
| `band` | `x`, `low`, `high`, optional `median`, `median_z` | a band between two curves with a median line; `median_z` see [Drawing order](#drawing-order) |
| `area` | `x`, `from`, `to` | a filled area between two curves |
| `bar` | `x`, `height`, optional `err`, `horizontal` (false), `width`, `base`, `error_cap` (0), `error_width` (1), `edge_color`, `edge_width` | bars at positions or category indices; `width` in axis units, positive |
| `box` | `positions`, `stats`, optional `width`, `median_color`, `median_opacity`, `whisker_opacity` | box plots, one `stats` per position |
| `violin` | `positions`, `densities` | violins, one `Density` (`values` and `density` of one length) per position |
| `histogram` | `edges`, `counts`, optional `base`, `edge_color`, `edge_width` | `edges` has one more value than `counts` and is not empty |
| `heatmap` | `rows`, `columns`, `values`, `scale`, optional `text`, `x_edges`, `y_edges` | a grid of cells colored by a color scale |
| `contour` | `x`, `y`, `values`, `levels`, optional `filled` (false), `scale`, `labels`, `label_size` | contour lines or filled bands |
| `text` | `x`, `y`, `text`, optional `anchor` (`start`), `size`, `weight` (`normal`), `family` (`sans`), `rotation` (0), `baseline`, `box`, `loc` | a text, see [Texts](#texts) |
| `arrow` | `x`, `y`, `x_from`, `y_from`, optional `head` (`filled`), `head_length`, `head_width`, `body`, `shrink` (0), `text`, `size`, `weight`, `anchor`, `baseline` | an arrow from a tail to a head |
| `rule` | `orientation` (`horizontal`, `vertical`), `value` | a line across the plot at `value` of the other axis |
| `polygon` | `paths` | filled polygons, each ring of `[x, y]` pairs with at least 3 points |
| `polygons` | `rings`, `polygon_ids`, `values`, `scale`, optional `missing`, `stroke`, `stroke_width` (0), `pickable` (false) | polygons colored by a value each |
| `image` | `png`, `extent`, optional `origin` (`upper`), `interpolation` (`auto`) | a raster image over a rectangle of the axes |

Details of the kinds:

- **bar**: outlined by the `line` of its style when the style gives one whose type is not `none`, else without outline. `base` (one per bar, matplotlib's `bottom`) stacks bars: a bar runs from its base to base plus height, its error bar at its end, and the axis sticks to the bases. `edge_color` (a color) and `edge_width` (pixels, not negative) are matplotlib's `edgecolor` and `linewidth`: with either, every bar is outlined, in the color of the element without `edge_color` and in the width of the line of the style (1 without one) without `edge_width`, e.g. white edges between stacked bars. The legend swatch draws the edge.
- **box**: `stats` are `low_whisker <= q1 <= median <= q3 <= high_whisker` and `outliers` (default empty). `width` (positive) is the width of a box in units of the x axis (matplotlib's `widths`), on a category axis a share of the slot of a category (two boxes side by side at ±0.2 with `width` 0.35); absent, half of the spacing of the positions. `median_color` and `whisker_opacity` style the median and the whiskers; `median_opacity` (between 0 and 1, the opacity of the style without) gives seaborn's opaque median in a translucent box.
- **histogram**: `base`, `edge_color` and `edge_width` as of bars. Every run of neighbouring bins is one outline, without seams between its bars; the bars have edges only with a line of the style or an edge field. The swatch draws the edge, so a white bin with a black edge shows in the legend.
- **heatmap**: `values` has one row per name of `rows`, each of the length of `columns`; `scale` is the ColorScale of the cells; `text` is the text of the cells in the same shape. Without edges the cells lie on the categories of the axes (a linear axis without categories becomes the category axis of the names of the first heatmap of its plot). `x_edges` are the edges of the columns on a numeric x axis instead: one more than the columns, at least 2, finite and strictly monotonic; column `j` spans `x_edges[j]..x_edges[j + 1]`, and the axis stays linear or log and sticks to the outer edges, as matplotlib's `pcolormesh`, so the heatmap shares its axis with another plot (the time of a space-time heatmap above a curve of the same time). `columns` may then be empty; names given must be as many as the columns of the edges. `y_edges` likewise for the rows. A picked cell along an axis of edges reads out its span (`x_low`, `x_high`, `y_low`, `y_high`). Heatmaps are drawn without antialiasing (`shape-rendering="crispEdges"` on their group), so the cells meet without seams.
- **contour**: `x` and `y` are the coordinates of the columns and rows of a grid, strictly monotonic; `values` one row per `y`, a gap no value; `levels` strictly increasing; `scale` a color scale; `labels` one per level (an empty one for none); `label_size` the `tick` size by default. Lines are drawn at the levels in the color of their level (else of the element) with the line of the style (matplotlib's `contour`), labelled inline as matplotlib's `clabel(inline=True)` places labels: on a line long enough, at its straightest block of a label width of vertices, no nearer than 1.2 label widths to an earlier label, rotated along the line and never upside down, the line broken 5 pixels beside it. With `filled`, the bands between neighbouring levels are drawn in the color of their middle (matplotlib's `contourf`; each band above its lower level up to its upper one, the first including its lower level), without antialiasing, so bands and cells meet without seams. Crossings are interpolated linearly on the cell edges, lines oriented and started as contourpy's. A cell corner is above a level when its value is greater than the level (contourpy's `z > level`), so a level at the least value of the data draws the edge of the region of that value and a level at the largest value draws nothing, as matplotlib. The axes stick to the ends of the grid.
- **arrow**: from (`x_from`, `y_from`) to (`x`, `y`), matplotlib's `annotate` and `FancyArrowPatch`: a line in the line of the style with a `head` of `open` (`->`), `filled` (`-|>`) or `none` (`-`), `head_length` and `head_width` 0.4 of the `tick` size each, ending 2 pixels before its ends. With `body` (a width in pixels) it is a filled arrow of that body (the `arrowprops` `width`, `headwidth`, `headlength`, the head three body widths by default), shortened by `shrink` (a share of its length) at both ends; its `opacity` is the opacity of the whole arrow, as matplotlib draws the alpha of its patch. An optional `text` at the tail (`size`, `weight`, `anchor`, `baseline`, the baseline by default) starts the arrow at the edge of the text. Without a color in the style the arrow takes the text color.
- **polygons**: `rings` are the rings of every polygon (each ring at least 3 `[x, y]` points in axis values, each polygon at least one ring); `polygon_ids` one per polygon, unique within the element; `values` one per polygon, a gap `null`; `missing` the color of a polygon without a value (`#d3d3d3`, the light grey of a heatmap cell without a value); `stroke` the color of the outlines (absent, every polygon is outlined in its own fill, which closes the antialiasing seams between neighbours); `stroke_width` in pixels, 0 for none. Polygon `k` is one `<path>` of its rings, filled by the even-odd rule (a ring inside another is a hole) with the color of `values[k]` on the scale, the color a color bar of the same scale shows for it. A gap, a value which is not finite and a value which is not positive on a log scale are drawn in `missing`, never black or transparent. The element takes no color of the cycle, its legend swatch is the middle color of its scale, and a pick in a polygon answers its position as `index`, its id as `label` and its `value` (none without one). The colors come from the values alone, so a page recolors a drawn figure without a new layout (`figure.update` and `plot.colors`, see [JavaScript](javascript.md#draw-a-figure)); the polygons of a `pickable` element are buttons there. `crates/plot/tests/render_polygons.rs` checks the lobule of pkpdsim (the fixture `lobule.json` by `scripts/lobule_fixture.py`) against the paths and fills python computes.
- **image**: `png` is the base64 of a PNG (the standard alphabet with its padding, at most 64 Mpx); `extent` is `[x0, x1, y0, y1]`, finite, each side of two different values; `origin` `upper` puts the first row at `y1`, `lower` at `y0`; `interpolation` is `auto`, `smooth` or `nearest`. As matplotlib's `imshow(image, extent=..., origin=...)`, the image is stretched over its extent in axis values (an extent running the other way mirrors it), the axes stick to its edges, it takes the `opacity` of its style and lies under the other elements of its plot (see `z`), e.g. the scan of a figure of a study under the data digitized from it. `auto` draws an image enlarged three times or more with square pixels and smooths it otherwise, as matplotlib's default; `nearest` always uses square pixels (`image-rendering: pixelated`, with `optimizeSpeed` as attribute). The SVG embeds the PNG as a `data:image/png;base64` URI and the PNG of the figure draws it; the `aspect` of the plot keeps the proportions of the image (matplotlib's default `aspect="equal"`). An image takes no color of the cycle, has no swatch and no pick, and makes the spec as large as its PNG. The python function `image_png(pixels)` gives the `png` of an RGB or RGBA array of shape `(rows, columns, 3 or 4)`, first row at the top, of integers from 0 to 255 or numbers from 0 to 1, as matplotlib reads an image.

### Error bars

- **Errors**: `xerr` and `yerr` of a curve and `err` of bars are an array of errors or `{"low": [...], "high": [...]}` (matplotlib's error of shape `(2, n)`): the error below and above every value, not negative, each of the length of the values. A gap (`null`) is a side which is not drawn, its half of the bar and its cap left out (a median with quantiles, an SD above the mean alone); a side of 0 has its cap at the value, as in matplotlib. A pick answers `yerr_low` and `yerr_high` of such errors.
- **Caps**: `error_cap` (not negative) is matplotlib's `capsize`, how far a cap reaches to each side of its bar, so a cap is `2 * error_cap` pixels long, in the panel and in the legend swatch; 0 draws none, so an error shorter than the radius of its marker still shows its caps. `error_width` (not negative) is the width of the error lines and caps in pixels (matplotlib's `elinewidth`). The swatch of a curve with error bars draws its caps in their width.
- **Layers**: within a `z` that holds the error bars of a curve outside of a `group`, parts are drawn in three layers, as matplotlib draws its patches (`zorder` 1), the bars of `errorbar` (2) and its line and markers (2.1): first the fills (`bar`, `area`, `band`, `heatmap`, `histogram`, `polygon`, `polygons`, `violin`, `box`, `image`, a filled `contour`), then the error bars of every curve, then the lines and markers and every other element (`curve`, `rule`, `text`, `arrow`, contour lines, the median of a band at its own `median_z`), each layer in element order (the left axis before the right one). So no fill of the same `z` covers an error bar, and no error bar covers a line or marker of the same or a higher `z`, whatever the order in the spec. Error bars of a lower `z` stay beneath, those of a higher `z` over. Within one curve: error bars, then line, then markers.
- In the SVG the error bars are a second group of the curve (class `sbmlsim-errors`, before the group of the curve) with its `data-element` and `data-legend`, so a page toggles, selects and dims both together; a consumer counting the groups `[data-element="<id>"]` of a curve with error bars counts two (`:not(.sbmlsim-errors)` selects the curve itself). In a `group` of the drawing, the error bars of its curves stay inside its `<g class="sbmlsim-group">`, first in it; the group keeps the place of its first element (in a layered `z`, the layer of that element), and its error bars count for no layer. A curve in axes coordinates or unclipped (`clip: false`) draws its error bars with its markers, as bars draw their error bars with the bars.

### Texts

- **Fields**: `size` is the font size, positive, the `tick` size of the fonts when absent; `weight` is `normal` or `bold`, so a schematic draws bold headings beside plain text. `family` `monospace` is measured 0.6 of its size per character and drawn with `font-family="ui-monospace, SFMono-Regular, Menlo, Consolas, Noto Sans Mono, monospace"` in the SVG and the embedded Noto Sans Mono in the PNG, so the columns of a table of lines padded with spaces align (a dot operator U+22C5 is written as the middle dot U+00B7, which every monospace font has); the python function `text_width(text, size, bold, family="monospace")` gives the measure.
- `rotation` is in degrees counterclockwise; a rotated text is anchored by the box of its rotated block, as matplotlib's default `rotation_mode`. `baseline` is `baseline`, `center`, `top` or `bottom` (absent, centred). `box` draws a box behind the text (matplotlib's `bbox`): `fill` white or `none`, `opacity` (1), `edge` (none), `edge_width` (1), `padding` (0.3 font sizes), `style` `square` (default) or `round`. `loc` (a legend location but `best`, without `x` and `y`) puts the text in a white box with a black edge in that corner of the panel, 0.4 font sizes of padding and 0.5 off the edges (matplotlib's `AnchoredText`).
- **Scripts**: every text of a figure draws `_{...}` as a subscript (0.7 of its size, lowered by 0.15 of it, mathtext's `sub1`) and `^{...}` as a superscript, measured so. A script in a text of another dominant baseline is corrected for its smaller size, so it sits where it does on an alphabetic baseline.
- **Spaces**: SVG collapses a run of spaces and drops spaces at the ends of a text, so the renderer writes a space after another one and a space at an end as a no-break space (U+00A0), which is as wide and which no renderer collapses: `"A  Circuit"` keeps its two spaces, as wide as the layout measures them.
- **Lines**: every text (figure and plot titles, axis labels with their unit, legend labels, text elements, color bar labels) may hold `\n`, which splits it into lines 1.2 font sizes apart, each a `<tspan>` with its own `x` and `y`. A text is as wide as its widest line, except the text of a heatmap cell, which stays one line: SVG draws it as one text, so a `\n` there is measured as the space it renders as. The figure title band grows by the lines after the first, centred in it; the lines of a plot title stack up from where a one-line title sits above the panel; the lines of an axis title or a color bar label stack outwards from the line next to the axis or bar, and the room of the axis grows by them; a legend entry grows by its lines, centred on the entry with the swatch at its middle, and the legend and the room of an outside legend take the grown entries; the lines of a text element are centred on its position.
- **Wrapping**: long titles wrap instead of being cut. A figure title or a row title wider than its room (centred over the panels, within the figure and 8 pixels off its edges), and a plot title wider than its room (centred over its panel within the canvas of its plot, the panel with the room of the axes of its column), break onto as many lines as needed: at spaces, as many words per line as fit; a word wider than the line goes on its own line, broken between its characters (a superscript or subscript counts as one); each line of a text with `\n` wraps on its own. The layout reserves the height of the wrapped lines and lays the figure out again (at most four times) while the room of a title changes. A legend above or below the grid (the `bottom` legend and the figure legends `top` and `bottom`) whose labels make it wider than the figure, also in one column, wraps every label at its column's share of the figure width and its title at the width of its entries, so it is at most as wide as the figure. Legends inside a panel, right of a plot or row, or at an anchor keep their labels, since the figure grows instead. The widths are those of the layout (`text_width`), so the SVG, the PNG and a page drawing with the wasm renderer break the same lines. The `<title>` of the SVG is the title as given.

### Style

| field | default | meaning |
|---|---|---|
| `color` | the cycle by element position | the color of the element |
| `opacity` | 1 | between 0 and 1 |
| `line` | `{"type": "solid", "width": 2}` | `type` `solid`, `dashed`, `dotted`, `dashdot` or `none`; `width` in pixels, not negative. Absent, every kind draws this default line except a bar, whose outline is only a line the style gives |
| `marker` | `type` `none` | see below |
| `fill` | none | `color` and `opacity` (1) |

`marker` has:

- `type`: `none`, `circle`, `square`, `triangle`, `diamond`, `cross`, `plus`, `x`, `triangle_down`, `triangle_left`, `triangle_right`, `star`, `x_filled`, `plus_filled`, `pentagon`, `hexagon`, `thin_diamond`, `octagon`, `tri_down`, `tri_up`, `tri_left`, `tri_right` (matplotlib's `^`, `D`, `+`, `x`, `v`, `<`, `>`, `*`, `X`, `P`, `p`, `h`, `d`, `8`, `1`, `2`, `3`, `4`)
- `size` (6), `edge_width` (1)
- `fill` and `edge` colors, absent the color of the element; `fill` may be `none` for a hollow marker, drawn as its edge alone
- `fill_style` (`full`, `left`, `right`, `bottom` or `top`, matplotlib's `fillstyle`), which half `fill` fills, and `fill_alt` (a color or `none`, the default; matplotlib's `markerfacecoloralt`), the fill of the other half

The markers have matplotlib's shapes for a `size`: the circle as wide as the size, the square of the side of the size, the triangles as wide and high as the size, the diamond a square of the side of the size on its corner and the thin diamond 0.6 as wide, the star, pentagon and hexagon in the circle of the size, the filled x and plus in the square of the size, and the plus and x as lines across that square. A half filled marker draws its two halves, each with the edge, so the edge runs around the marker and between the halves, as matplotlib draws it; triangles, pentagons and stars are split where matplotlib splits them (a tenth of the size off the centre for a triangle). A marker of lines has no fill and ignores the fill style.

### Color scales

A `ColorScale`:

| field | default | meaning |
|---|---|---|
| `name` | none | a color map of matplotlib, see below; refused together with `stops` |
| `stops` | none | a color map of colors at positions, see below; a scale has `name` or `stops` |
| `low`, `high` | required | the range of values; `high` above `low`, or equal to a finite `low` (a scale of one value) |
| `center` | none | the value at the middle of a diverging map, between `low` and `high`; matplotlib's `CenteredNorm` is a `center` between ends equally far from it |
| `log` | false | a log scale; `low` must be positive |
| `gamma` | none | matplotlib's `PowerNorm`, positive, not with `log` or `center`: a value at the share `t` takes the color at `t^gamma`; its bar has its colors evenly along it and its ticks at their shares |
| `start`, `end` | 0, 1 | the part of the map the values take, `0 <= start < end <= 1` |

The values from `low` to `high` take the part `start..end` of the map, and a value beyond an end the color of that end. The lines of a scan which leave out the lightest colors of viridis take `end: 0.85`, and a bar of that scale shows exactly the colors of the lines over exactly the range of the data. In a scale of one value (a readout which is the same in every zone at the start of a simulation) every value takes the middle color of `start..end`, and its color bar is that one color with one tick at its middle, labelled with the value to 4 significant digits. A `high` below `low` is refused.

`stops` is `[[0.0, "#rrggbb"], [0.3, "#rrggbb"], ..., [1.0, "#rrggbb"]]`, matplotlib's `LinearSegmentedColormap.from_list(name, [(0.0, c0), (0.3, c1), ...])`: at least two stops, the first at 0 and the last at 1, the positions not decreasing (two stops at one position are a step), the colors `#rrggbb`. Its 256 colors are interpolated linearly in sRGB between the stops as matplotlib's lookup table, so a value has the color matplotlib gives it: the scans of the renal and hepatic classes use maps of the colors of their classes, and a map without the light centre of `rdbu_r` is its colors at the remaining positions.

The names are the sequential and diverging maps of matplotlib in lower case, each also reversed as `<name>_r`, the values of `COLOR_SCALES` in Rust and in python:

| group of matplotlib | names |
|---|---|
| perceptually uniform sequential | `viridis`, `plasma`, `inferno`, `magma`, `cividis` |
| sequential | `greys`, `purples`, `blues`, `greens`, `oranges`, `reds`, `ylorbr`, `ylorrd`, `orrd`, `purd`, `rdpu`, `bupu`, `gnbu`, `pubu`, `ylgnbu`, `pubugn`, `bugn`, `ylgn` |
| sequential (2) | `binary`, `gist_yarg`, `gist_gray`, `gray`, `bone`, `pink`, `spring`, `summer`, `autumn`, `winter`, `cool`, `wistia`, `hot`, `afmhot`, `gist_heat`, `copper` |
| diverging | `piyg`, `prgn`, `brbg`, `puor`, `rdgy`, `rdbu`, `rdylbu`, `rdylgn`, `spectral`, `coolwarm`, `bwr`, `seismic`, `berlin`, `managua`, `vanimo` |

A map is the 256 colors of matplotlib's lookup table (`matplotlib.colormaps[name](i)` for `i` in `0..256`, written by `crates/plot/src/colors_table.py` with the matplotlib version it names), and `<name>_r` those of matplotlib's `<name>_r`. A name in matplotlib's case (`Blues`) is refused with the lower case name as a hint.

The python function `color_scale(name, low, high, values, center=None, log=False, start=0.0, end=1.0, gamma=None)` gives the `#rrggbb` of values on a scale, so a page and a file color a legend swatch alike; `name` is a name of `COLOR_SCALES` or the stops of a map, a list of `(position, "#rrggbb")`. It raises `ValueError` for an unknown name, for stops which are no color map, for a part which is not `0 <= start < end <= 1` and for a `gamma` which is not positive.

The python function `text_width(text, size, bold=False, family="sans")` gives the width in pixels of a text at the font size `size` px in Inter Regular or Bold (or `monospace`), exactly the measure of the layout, so a caller needs no width table of its own; a text of several lines is as wide as its widest line.

### Color bars

| field | default | meaning |
|---|---|---|
| `scale` | required | the ColorScale |
| `label` | none | the label |
| `ticks` | computed from the scale | tick values, between `low` and `high` |
| `tick_labels` | the numbers of the ticks | one label per tick, which needs `ticks` (but see `categorical`) |
| `categorical` | false | one band of one color per integer from `low` to `high`, see below |
| `marks` | none | lines across the bar, each `{"value", "color", "width"}`, see below |
| `placement` | `right` | `right`, `top`, `bottom`, `inset`, `strip` or `panel`, see below |
| `loc` | `upper_right` | the location of an `inset` bar, a legend location but `best`; refused for another placement |
| `length` | 1 (inset 0.5) | the length as a share of what the bar runs along, above 0 and at most 1 (matplotlib's `shrink`), the bar centred on it |
| `thickness` | 12 pixels | the thickness |
| `extend` | `neither` | `neither`, `min`, `max`, `both` (matplotlib's `extend`): triangles in the colors of the ends, 0.05 of the bar long, the bar shorter by them |
| `rows` | 1 | a bar right of its panel spans that many rows of the grid from the row of its plot (matplotlib's `fig.colorbar(..., ax=axes[:, -1])`) |
| `tick_side` | above a bar above a row, else below | `top` or `bottom`: the side of the ticks, tick labels and label of a horizontal bar (`top`, `bottom`, `inset`), matplotlib's `ticklocation` |

- **Categorical**: a categorical bar draws one band per integer from `low` to `high` (both integers, a linear scale, at most 256 bands), the band of `k` in the color of the value `k`, with its ticks (the integers among the ticks of the scale unless `ticks` gives them) at the middle of their bands. Its `tick_labels` may stand without `ticks`, one per band (`high - low + 1`). It labels the lines of a scan over named values.
- **Marks** are lines across the bar at values of its scale (matplotlib's `cbar.ax.axhline`, the default of a scan): the value between the ends of the scale, the color black and the width 2 pixels by default, drawn over the colors and under the outline.
- **Placements**:
    - `right`: vertical right of the panel, the low end at the bottom; `length` is a share of the height of the panel.
    - `top`: horizontal above the panels of the row of its plot, centred over them, with ticks, tick labels and label above it (matplotlib's `fig.colorbar(..., location="top")` over the axes of a row). The room above the row grows by it, above the plot titles. One bar per row goes above it; `length` is a share of the span of the panels of the row (0.4 for a bar of 40 % of the row).
    - `bottom`: horizontal below the panels of the row and their axes, centred under them (matplotlib's `location="bottom"`, below the grid for the last row), the row grown by it. One bar per row goes below it.
    - `inset`: horizontal inside the panel at `loc`, with ticks, tick labels and label below it (matplotlib's horizontal color bar in `ax.inset_axes`), `LEGEND_INSET` from the edges of the panel; `length` is a share of the width of the panel. A legend location whose frame overlaps an inset bar loses to every location which does not, the least overlap first, so a legend at `best` goes around it.
    - `strip`: the colors along the top of the panel, as wide as it and `thickness` high (0.03 of the panel by default), without ticks, labels or outline; a legend at `best` avoids it.
    - `panel`: vertical in place of the panel of its plot, which draws nothing else, as wide as the panel without a `thickness`, its ticks and label right of it: a figure of a color bar alone.
- A horizontal bar runs from its low end at the left, its tick labels centred on their ticks, the lines of a multi-line tick label stacked away from the bar.

### Legends

- **Inside**: a legend `inside` goes to the location of its plot (of a row legend: of its rightmost plot with a legend), its `legend_loc` or else the `loc` of the legend settings. A fixed location puts it there, `LEGEND_INSET` (6 pixels) from the edges of the panel, whatever data it covers. A legend which does not fit into its panel goes outside, right of its plot (its row).
- **`best`** ranks the nine locations of matplotlib (upper right, upper left, lower left, lower right, the middle of the left, right, bottom and top sides, and the center, in this order on a tie) by the badness of matplotlib's `Legend._find_best_position`: the vertices of lines strictly inside the frame (every point of a curve, also of markers alone, the caps of error bars, the ends of a rule, the outline of a band, an area, a violin or a polygon, the lines of a box, an arrow), the boxes overlapping it (every bar and histogram bin, every text) and the lines with a segment meeting it; a heatmap and contours count nothing, as matplotlib's collections without offsets, and neither do the segments of a curve of markers alone. The legend takes the first location whose frame, grown by the reach of the marks of the plot (half its widest line, marker or error bar cap), meets no data: no vertex, segment or marker of a line, no error bar line, no bar or text, no interior of a band, an area (each run between two gaps on its own), a violin, a polygon or a box body, no head or body of an arrow, and no heatmap, contour or image. Without such a location it goes outside, right of its plot (its row), so it hides no data. The legend of an inset plot stays in its panel at the location of least badness. A legend at `best` also goes around inset plots, inset and strip color bars, and the legends placed before it in the panel.
- **Outside**: a legend right of a plot or a row (`outside`, or an `inside` legend which does not fit) widens the figure by its room, and a legend taller than its row heightens it; the panels keep their size.
- **Bottom**: the legend `bottom` is one legend of the figure below the grid, matplotlib's `fig.legend(loc="lower center", ncols=n)`. Its entries are those of all plots, merged as in a row legend (`legend_order` and `declared_legends` of every plot), in `columns` columns filled top down, then left to right, each column as wide as its widest label and the columns two font sizes apart. It is centred on the figure, `LEGEND_GAP` (10 pixels) below the room of the last row, the figure grows down by it, and the `title` of the legend settings is centred above the entries. The plots then have no legends of their own, whatever `scope` says.
- **Titles**: a plot legend takes the `legend_title` of the plot, a row legend the first `legend_title` of its row, drawn centred above the entries in the legend font, the frame grown by it.
- **Further legends of a plot** (`legends`, matplotlib's second legend via `ax.add_artist`), each a PlotLegend: `groups` (required; these groups leave the legend of the plot), `title`, `loc` (`best`, avoiding the legends placed before it), `anchor` (as `legend_anchor`), `columns`, `family`, `size` (of labels and title, positive), `weight` (of the labels; the title keeps `legend_weight`, as matplotlib's legend title) and `frame` (true; without a frame no background either).
- **Legends of the figure** (`legends` of the figure), each a FigureLegend: `groups` (required; taken out of the legends of all plots), `position` (required), `title`, `columns`, `family`, `size`, `weight`, `frame` (true) and `column`. `position`:
    - `right`: right of the grid at its top, right of the row legends (matplotlib's `"outside right upper"`).
    - `bottom`: below the grid, centred (matplotlib's `"outside lower center"`).
    - `top`: below the title of the figure, centred on it (matplotlib's `fig.legend(loc="outside upper center")`), the grid moved down by it; without `columns`, as many columns as fit into the width of the figure.

    Two legends of one side are stacked, and the figure grows by them. `column` (a column of the grid) centres a `top` or `bottom` legend on the panels of that column: of the plots which span it alone, else of every plot over it (matplotlib's `bbox_to_anchor` of a figure legend at the middle of a column). Legends of different columns sit side by side, each column stacking its own, and the legends of the whole figure go above them (`top`) or below them (`bottom`).

### Layout

- The `width` and `height` of the spec are the size of the figure before its legends grow it, see [Legends](#legends). A grid whose plots cannot have their least panel (20 pixels over their span) in the size of the spec grows the figure as well, so no plot is drawn beyond its edge.
- A panel keeps the size the layout gives it, however small, and an axis whose tick labels and tick marks are hidden takes no room for them.
- The SVG has the grown size as its `width`, `height` and `viewBox`, the PNG is the grown size times `dpi / 72`, and the geometry reports it as `width` and `height`. A page sizes its container from the geometry, not from the spec.

### Drawing order

- **`z`** (a finite number, matplotlib's `zorder`): the elements of a plot are drawn by increasing `z`, those of the left and right y axis together (all in the plot group of the panel); on a tie, the left axis before the right one, each in spec order. Absent, 0, and -1 for an image, which goes under the other elements as matplotlib's image (`zorder` 0) under its patches and lines. Error bars are layered within a `z`, see [Error bars](#error-bars).
- **`median_z`** of a band draws the median line at this `z` among the elements of the plot (on a tie right after the element before it in the spec, its band first), while the area keeps the `z` of the band. E.g. the areas of every band beneath every line (`z` -0.5) and the medians with the lines (`median_z` 0), so a median stays visible over the areas of the other bands. The median is a group of its own (class `sbmlsim-median`, after the group of the band, which stays and is empty when the band draws no area), with the `data-element` and `data-legend` of the band, so a page toggles, selects and dims both together. The band stays one element: one legend entry with its usual swatch. A pointer on the median picks the band (its label, `x`, `low`, `high` and `median`), also over the area of another element: the median is picked on its stroke (within half its width, at distance 0) at its `median_z`. A curve is measured from the centre of its line, so where a curve is drawn over such a median, a pointer on the stroke of the median beside the centre of the curve (or of a marker on it) picks the band. Without a median `median_z` draws nothing; without a line no median is drawn.
- **Picks** follow the drawing: of points at the same distance from the pointer, the pick takes the element drawn last (by `z`, the left axis before the right one on a tie). A pointer on the column of a band, an area or the whisker of a box is at distance 0 exactly, so the columns of several elements at one x tie.

### Drawings

A figure can be a technical drawing, a schematic or a map.

- **The ink of the page**: every color of the spec but the stops of a color scale may be `currentColor` (in this spelling), e.g. the `color`, `fill` and marker colors of a style, the `edge_color` of bars, the `stroke` and `missing` of `polygons`, a frame or tick label colors. The SVG writes it as is (`stroke="currentColor"`, `fill="currentColor"`, with the opacity of the element), legend swatches and the markers of the defs included, so a page draws the element in the color of its own text, light or dark, without a stylesheet. The JavaScript figure and `plot.wasm` draw the same SVG, and `colors` of a `polygons` element answers `currentColor` for a polygon without a value whose `missing` it is. A PNG is placed in no page: it draws `currentColor` as the ink of the light theme, `#1b1f24` (the root of the SVG it rasterizes gets that `color`).
- **`drawing: true`** draws no paper (no `charton-background`, so the SVG is transparent where nothing is drawn) and crops the figure to the union of the panels of its plots, laid out so that this union is `width` by `height`. The figure is laid out at the size of the spec grown by the room around its panels, again while that room changes with the size (at most four layouts). Where the room does not depend on the size, as for a plot whose axes draw nothing (`label_visible`, `ticks_visible` and `line_visible` false), the panel is exactly `width` by `height`, and axes from 0 to `width` and 0 to `height` are one pixel per unit. The SVG is that union, its `width`, `height` and `viewBox` from 0, and the geometry and the pick use the same pixels: the panel of a single plot is at `(0, 0)`. The figure title is not drawn, and what lies outside of the panels (axes, plot titles, outside legends, color bars beside them) is outside of the figure. The PNG of a drawing is on white, as every PNG, which has no transparency.
- **Groups**: `group` of an element names a group of the drawing. The elements of a plot with the same group are drawn in one `<g class="sbmlsim-group" data-element="<group>">` inside the panel, at the place of the first of them in the drawing order (`z`, the right axis after the left one on a tie) and the others right after it in their order. So a group is one region of the SVG, e.g. the outline, fill and label of a part of a drawing, which a page opens as a whole ([sbmlsim-web](https://github.com/matthiaskoenig/sbmlsim-web) takes the `data-element` of a drawing as the key of a region; the `data-element` of an element inside the group is not one). Every element keeps its own `<g data-element="<id>">` inside, with its legend, its pick and its state in the JavaScript figure (a group has no state of its own). A group is not empty, lies in one plot and is no id of an element of the figure (both are `data-element` of the drawing); an element drawn unclipped (`clip: false`), whose mark is drawn after the panel, is in no group.

### Encoded columns

A column of an element (an array of numbers in which `null` is a gap) may also be written as the object `{"f64": "<base64>"}`: the base64 (RFC 4648, the standard alphabet with its `=` padding, no line breaks) of its doubles, each the 8 bytes of an IEEE 754 binary64 in little endian order. A column of n values is `4 * ceil(8 n / 3)` characters, about 10.7 bytes per value, where the shortest decimal text of a simulated double takes 17 to 24 bytes with its comma. A figure of 1010 curves of 455 simulated points is 17.8 MB as decimal arrays and 10.0 MB encoded, 10.9 bytes per value with the fields of every curve (`python/tests/test_chart_columns.py`; the size of the dose dependency figure of [#214](https://github.com/matthiaskoenig/sbmlsim-core/issues/214)).

```json
{"id": "c", "kind": "curve", "x": {"f64": "AAAAAAAAAAAAAAAAAADwPw=="}, "y": [0.5, null]}
```

- **Exact**: every finite double reads back bit for bit, `-0.0` and subnormals included, so a figure is drawn from the numbers the writer had.
- **Gaps**: a value which is not finite (a NaN of any sign and payload, an infinity) is a gap, as `null` is in an array. A writer writes a gap as the quiet NaN `0x7ff8000000000000` (the bytes `00 00 00 00 00 00 f8 7f`), so the numbers of a column have one text.
- **Where**: every array of numbers in which `null` is a gap takes either form: `x`, `y`, `xerr` and `yerr` of a curve; `x`, `low`, `high` and `median` of a band; `x`, `from` and `to` of an area; `x`, `height`, `base` and `err` of bars; the `positions` of boxes and violins and the `values` and `density` of a violin density; `edges`, `counts` and `base` of a histogram; every row of the `values` of a heatmap and of contours, and their `x_edges`, `y_edges`, `x` and `y`; the `values` of polygons. An error of two sides takes it per side, `{"low": {"f64": "..."}, "high": [...]}`. The two forms mix freely within a spec, and column lengths are checked as for arrays. Every other numeric field (`ticks`, the `rings` of polygons, a single number) stays plain JSON.
- **Refused**: an object with another key than `f64`, and a text which is no such base64 or whose bytes are no whole doubles, with the path of its element, as a wrong value of an array (``plots[0].elements[0]: `f64` holds 7 bytes, which are no whole doubles of 8 bytes``).
- **Writers**: `Chart.to_json` and `Chart.save("*.json")` encode a column of a curve, a band or an area of at least 64 values (`sbmlsim_core.chart.DENSE_COLUMN_LENGTH`) and write a shorter one as an array, so a small spec stays readable and its data points stay text; `Chart.spec()` gives arrays. `sbmlsim_core.chart.plain_spec` turns every encoded column of a spec into an array (`plain_spec(json.loads(chart.to_json())) == chart.spec()`), `column_values` gives the numbers of a column of either form as a numpy array and `encode_column` the encoded form of numbers, see [Charts](chart.md). In JavaScript, `columnValues` of `sbmlsim-core/plot` gives a `Float64Array` of a column of either form. The renderer writes arrays (the `Serialize` of `Figure`).

### Errors

A refused spec is reported as `path: what is wrong`, the path in the notation of the spec, e.g. `plots[0].elements[1].y: 3 values, x has 4`, `plots[0].x.categories: a category axis needs categories`, `plots[0].elements[0].scale.name: unknown color scale ...` or `contract: expected figure/1, got ...`. Besides the shapes above, the checks are:

- plot ids and element ids are unique within the figure (the element ids of all plots together), and a plot lies in the grid
- an element on `y2` needs the axis
- colors are `#rrggbb` or `currentColor`; a marker fill may also be `none`, a `fill_alt` a color or `none`; the stops of a color scale are `#rrggbb` only
- a key of `legend_swatches` is a legend group of its plot (`plots[0].legend_swatches.<group>: ... is no legend group of the plot`)
- opacities lie between 0 and 1; widths and sizes are not negative, an `error_width` and an `error_cap` too; the `width` of a box, `fonts.plot_title` and the `size` of a text are positive; a text `weight` is `normal` or `bold`; `legend.columns` is at least 1
- an `aspect` is `equal` or a positive number
- a plot has `colorbar` or `colorbars`, not both
- a scale has a `name` or `stops`, not both, and stops are a color map as above (`plots[0].colorbar.scale.stops[1]: the last stop must be at 1`)
- a color bar has ticks between the ends of its scale and as many tick labels as ticks; its marks lie between the ends of its scale; its `loc` is that of an inset and not `best`; its `length` is above 0 and at most 1 and its `thickness` positive; one bar of a row goes above it (`plots[1].colorbar.placement: row 0 has a bar above it already, plots[0].colorbar.placement`)
- an axis with `ticks` is no category axis; its ticks are finite (positive on a log axis) and as many as its `tick_labels`, which need them
- the edges of a heatmap are as described above, and the counts of `values` and `text` along an axis with edges follow the edges (`plots[0].elements[0].values[1]: 2 values, x_edges gives 3`)
- the `group` of an element is not empty, its elements lie in one plot (`plots[1].elements[0].group: group `pump` is in plot `map` already`), it is no id of an element of the figure, and an element drawn unclipped is in none

## Semantic classes of the SVG

The SVG carries plain light-theme values as presentation attributes and no `var()`, which renderers outside of a browser (cairosvg, Inkscape) do not read. A page restyles it with a stylesheet on the classes and attributes below. They are its styling contract: the list is exhaustive, `figure/1` writes no other class or `data-` attribute, and none is renamed or removed within the contract.

| class or attribute | on | what it is |
|---|---|---|
| `sbmlsim-figure` | root `<svg>` | the figure |
| `sbmlsim-figure-title` | `<g>` | the title of the figure |
| `sbmlsim-plot`, `data-plot="<id>"` | nested `<svg>` | a plot, its canvas |
| `charton-background` | `<g>` | the background of a panel |
| `charton-title` | `<g>` | the title of a plot |
| `charton-plot` | `<g>` | the panel the data is drawn in, clipped to it; a plot whose markers reach past an edge of its panel is clipped to the panel widened by their reach, and its layers but the markers to the panel itself, see [Limits](#limits) |
| `charton-grid` | `<g>` | the grid lines of a panel |
| `charton-axis` with `charton-axis-x`, `charton-axis-y` or `charton-axis-y2`, `data-axis="x"`, `"y"` or `"y2"` | `<g>` | an axis |
| `charton-axis-line`, `charton-tick`, `charton-tick-label`, `charton-axis-title` | `<g>` | the line, the ticks, the tick labels and the title of an axis; an axis with `line_visible` false has no `charton-axis-line` |
| `sbmlsim-element sbmlsim-<kind>`, `data-element="<id>"`, `data-legend="<group>"` | `<g>` | an element of the kind `<kind>` (`curve`, `band`, `area`, `bar`, `box`, `violin`, `histogram`, `heatmap`, `text`, `rule`, `polygon`, `polygons`); `data-legend` when it is in a legend group |
| `data-index="<k>"`, `data-polygon="<id>"` | `<path>` | the polygon `k` of a `polygons` element and its id, inside the group of its element |
| `sbmlsim-group`, `data-element="<group>"` | `<g>` | a group of elements of a plot, holding the groups of its elements in the panel |
| `sbmlsim-element sbmlsim-band sbmlsim-median`, `data-element="<id>"`, `data-legend="<group>"` | `<g>` | the median of a band drawn at its own `median_z`, a second group of the band with its id and group |
| `sbmlsim-element sbmlsim-curve sbmlsim-errors`, `data-element="<id>"`, `data-legend="<group>"` | `<g>` | the error bars of a curve, a second group of the curve with its id and group, drawn over the fills and beneath the lines and markers of its `z`, see [Error bars](#error-bars) |
| `charton-mark` with `charton-mark-path`, `charton-mark-polygon`, `charton-mark-point` or `charton-mark-text` | `<g>` | the marks of an element: lines, filled shapes, markers and texts |
| `sbmlsim-legend`, `data-plot="<id>"` or `data-row="<n>"` | `<g>` | a legend, of a plot or of a row of the grid |
| `sbmlsim-legend-frame` | `<rect>` | the frame of a legend |
| `sbmlsim-legend-entry`, `data-legend="<group>"` | `<g>` | an entry of a legend, of a `sbmlsim-legend-swatch` and a `sbmlsim-legend-label` |
| `sbmlsim-colorbar` | `<g>` | the color bar of a plot, with `sbmlsim-colorbar-ticks`, `sbmlsim-colorbar-tick-labels`, `sbmlsim-colorbar-label` and `sbmlsim-colorbar-marks`; a bar above a row also has the class `sbmlsim-colorbar-top` and is drawn by the figure after the plots, a bar below a row `sbmlsim-colorbar-bottom`, an inset `sbmlsim-colorbar-inset` |
| `sbmlsim-contour-line`, `sbmlsim-contour-band`, `sbmlsim-contour-label` | `<path>`, `<g>` | the lines, the filled bands and the labels of a contour element |
| `sbmlsim-arrow`, `sbmlsim-arrow-head` | `<path>` | the line or the body and the head of an arrow |
| `sbmlsim-image-raster` | `<image>` | the raster of an image element in its group `sbmlsim-image` |
| `sbmlsim-text-box` | `<rect>` | the box of a text |
| `sbmlsim-unclipped` | `<g>` | the part of an element drawn after the panel without its clip, with the `data-element` of its element |
| `sbmlsim-frame`, `sbmlsim-inset-panel` | `<rect>` | the frame of a panel and the white panel of an inset |
| `sbmlsim-row-title` | `<g>` | the title of a row of the grid |
| `sbmlsim-axis-multiplier` | `<g>` | the multiplier `×10^n` of the tick labels of an axis, inside the group of its axis |
| `sbmlsim-legend-title` | `<text>` | the title of a legend; the legend below the grid is a `sbmlsim-legend` with `data-figure="legend"` |
| `sbmlsim-error` | `<text>` | the message of a plot the renderer could not draw, in place of its marks |

A marker of an element is a `<use href="#<plot>-marker-<k>" x="..." y="...">` per piece of its glyph inside the `charton-mark-point` group of its element, with the `opacity` of its style. The piece `<plot>-marker-<k>` is a `<circle>`, `<rect>` or `<path>` centred at the origin with its fill and edge, defined once in the `<defs>` and shared by every marker of the plot with the same piece (one piece per marker, two for a half filled one). A PDF writer such as Typst draws a shared piece as one object. The legend swatches draw their markers in place.

The gradient of a color bar is a `<linearGradient>` with the id `<plot>-colorbar` for the first bar of a plot and `<plot>-colorbar-<k>` for the bar `k` of `colorbars` (from 0, so `-colorbar-1` is the second). A categorical bar has no gradient: its bands are one `<rect>` per integer, from the bottom up, inside its `sbmlsim-colorbar` group.

A page toggles the elements of a legend group (those with the same `data-legend`) by clicking the entry of that `data-legend`. `attachFigure` and `hydrateFigures` (see [JavaScript](javascript.md#interactive-figures)) do so and add the following, which is not part of the SVG `figure/1` writes:

| class or attribute | on | what it is |
|---|---|---|
| `sbmlsim-hidden` | `[data-element]` | the element is in a hidden legend group (`display: none`) |
| `sbmlsim-selected` | `[data-element]` | the element is in the selected legend group |
| `sbmlsim-dimmed` | `[data-element]` | another group is selected, so the element is drawn at a quarter of its opacity |
| `role="button"`, `tabindex="0"`, `aria-pressed` | `.sbmlsim-legend-entry[data-legend]` | the entry is a toggle button; `aria-pressed="true"` means its group is shown, `"false"` that it is hidden |
| `role="button"`, `tabindex="0"`, `aria-label` | `[data-polygon]` of a `pickable` `polygons` element | the polygon is a button named by its id, which a click, Enter or Space picks: the event `sbmlsim-pick` on the container with `{element, polygon, index}` |
| `sbmlsim-tooltip` | `<div>` in the container | the read-out of the point under the pointer, `role="status"` |
| `sbmlsim-figure-style` | `<style>` (an id) | the stylesheet of these classes, injected once per document |
| `data-figure="<key>"`, `data-figure-spec="<key>"`, `data-figure-spec-src="<url>"`, `data-hydrated` | `<figure>`, `<script type="application/json">`, `<figure>`, `<figure>` | the markup of a figure of a static report: the container of the inline SVG, its `figure/1` spec as a child or as a script beside the page, and the mark of a figure which was attached |

Keyboard on a legend entry: Enter or Space toggles its group, Shift+Enter selects it, and Escape clears the selection (with the focus or the pointer last in the figure). A click on a data point or on the line of a curve selects its group; a second click clears it. The script of a spec must be a direct child of its `figure[data-figure]`, and its text is the JSON of the spec with `</` written as `<\/`.

Coordinates have at most two decimals, and a primitive with a coordinate which is no finite number is not written.

## Python

```python
import json
import sbmlsim_core

spec = json.dumps(figure, allow_nan=False)  # a figure/1 dict, a gap is None
svg = sbmlsim_core.render_svg(spec)  # str
png = sbmlsim_core.render_png(spec, dpi=144.0)  # bytes, 72 dpi is the drawn size
png = sbmlsim_core.render_png(spec, dpi=144.0, threads=1)  # on one thread
geometry = sbmlsim_core.figure_geometry(spec)  # width, height, plots, legend_entries
hit = sbmlsim_core.pick(spec, 120.0, 80.0, 8.0)  # dict or None
colors = sbmlsim_core.color_scale("viridis", 0.0, 1.0, [0.0, 0.5, 1.0])
names = sbmlsim_core.COLOR_SCALES  # viridis, viridis_r, ..., blues, blues_r
width = sbmlsim_core.text_width("Smith2001", 13.0, bold=True)  # 68.08 px
png_text = sbmlsim_core.image_png(pixels)  # the `png` of an image element
```

- `render_svg`, `render_png`, `figure_geometry` and `pick` take the JSON text of the spec and raise a `ValueError` with the path and message of an invalid spec. `render_png` raises a `RuntimeError` for a figure which cannot be rasterized, e.g. an image of more than 64 Mpx.
- A column of a spec is an array of numbers and `None`, or `{"f64": "<base64>"}` (see [Encoded columns](#encoded-columns)); `sbmlsim_core.chart.encode_column`, `column_values` and `plain_spec` write and read the second form.
- **Geometry**: `width` and `height` are the size the figure is drawn at (see [Layout](#layout)); `plots` has per plot its `id`, its panel `rect` (`x`, `y`, `width`, `height` in pixels) and its `x`, `y` and `y2` scales (`kind`, `low`, `high`, `reverse`); `legend_entries` has per entry its `legend` group, its `owner` (a plot id, `row:<n>`, or `figure` for the legend below the grid) and its `rect`.
- **Pick**: a hit has the `plot`, the `element`, the `legend` group, the `index` of the point in the data of the element (the cell of a heatmap in row order), the `values` at the point in data units (`x`, `y`, `xerr`, `yerr` of a curve, `low`, `high` and `median` of a band, the five numbers of a box, `value` of a heatmap cell, with `x_low`, `x_high`, `y_low` and `y_high` along the edges of a heatmap over edges, and so on) and the `label` (of a heatmap cell `row / column`, the names it has). A pointer is measured against the points of the elements; a curve which draws its line is also picked along its segments, answering with the nearer end, so a pointer on the line between sparse points picks the curve. The median of a band at its own `median_z` is picked along its stroke as the band, and of points at the same distance the element drawn last wins (see [Drawing order](#drawing-order)).
- `sbmlsim_core.plot_wasm()` gives the bytes of `plot.wasm`, so a page which inlines everything needs no file.

The chart builder `sbmlsim_core.chart` (`Chart`, `ChartPlot`, `ChartAxis`) builds a spec in python from numbers, quantities and data arrays and draws it with these functions, see [Charts](chart.md).

## JavaScript

`js/plot.mjs` (the export `sbmlsim-core/plot`) loads `plot.wasm`; it is documented on the [JavaScript page](javascript.md#draw-a-figure) and in `js/README.md`:

```js
import { loadPlot } from "sbmlsim-core/plot";

const plot = await loadPlot(new URL("./plot.wasm", import.meta.url)); // or its bytes or a WebAssembly.Module
const svg = plot.render(spec);
const figure = plot.prepare(spec);          // parsed and laid out once
canvas.onpointermove = (e) => show(figure.pick(e.offsetX, e.offsetY));
figure.dispose();
```

`loadPlot` takes a URL, a path (Node), the bytes of `plot.wasm` or an already compiled `WebAssembly.Module`, which a page loading several renderers compiles once. A prepared figure answers `svg()`, `geometry()` and `pick(x, y, radius)` without parsing or planning again. A refused spec raises a `PlotError` with `path: what is wrong`, and the `Plot` stays usable; a panic or a trap breaks the instance, every later call throws, and `loadPlot` gives a new one.

## The module and its ABI

`plot.wasm` is built for `wasm32-wasip1` and exports a C ABI like `compiler.wasm`: `allocate`, `render`, `geometry`, `pick`, `colors` (the fills of the values of a `polygons` element), `deallocate`, and `prepare`, `render_prepared`, `geometry_prepared`, `pick_prepared`, `release` for prepared figures. The precise contract, the five WASI functions it imports and why the target is `wasm32-wasip1` are documented in the crate `crates/plot-wasm` (`src/lib.rs`).

## PNG

PNG is drawn natively only, behind the feature `png` of the crate (enabled by the python package, not by the wasm module).

- **Rasterizing**: the SVG is rasterized with resvg at `dpi / 72` times the drawn size of the figure (the `width` and `height` of the geometry). The pixels are opaque RGB on white, written as an RGB PNG.
- **Fonts**: the binary embeds Inter (OFL-1.1), so a PNG does not depend on the fonts of the machine, and subsets of Noto Sans Mono (Regular and Bold, the family `monospace`) and Noto Sans Math (OFL-1.1). Noto Sans Math draws the arrows and mathematical operators Inter lacks, such as the dot operator U+22C5 of a unit (`mg⋅l⁻¹`), as the fallback of Inter; the layout measures them with that font's advances, from the tables of `text.rs`, next to the signs of units Inter has (`·`, `×`, `−`, `µ`, `°`, `±`, `≤`, `≥` and the superscript and subscript digits). The notices of the fonts and crates are in `THIRD_PARTY.md`.
- **Limit**: an image is at most 64 Mpx (`64 * 1024 * 1024` pixels, 256 MiB of pixels in memory); a larger one, of a large figure at a high dpi, is refused with a `RuntimeError` naming its size.
- **Threads**: the PNG is drawn and encoded on several threads. `render_png` of python and `Chart.png` and `Chart.save` take `threads` (at least 1); without it, the variable `SBMLSIM_CORE_PNG_THREADS` bounds the threads, else every CPU of the process is used. A host which draws its figures in a pool of processes passes 1. In the crate: `render_png_threads`, `PNG_THREADS_VARIABLE`.
- **Same pixels and bytes on any number of threads**: for every element a figure spec draws, the pixels are resvg's, bit for bit (what a spec never draws, such as a pattern paint, an image other than a PNG, a mask, a filter or a clip path of clipped groups, goes through resvg's `render_node` from the corner of the element, which a float rounding can move by a fraction of a pixel). The layers no other layer holds (resvg draws an isolated group, a clip path or an opacity, on a layer of its own, and every plot clips its marks so) are drawn first, side by side, each exactly as resvg draws it; then everything is composited onto the image in tree order, in strips of 128 rows on the threads, which gives the pixels of one composite since a layer lies on whole pixels at an integer offset. The white background over the white image is skipped. The rows are filtered with Up and deflated with zlib-rs at level 5 in pieces of 256 rows, each a deflate stream ended by a sync flush, one zlib stream together (as pigz does), so the PNG bytes are the same on any number of threads too. The tests compare the pixels of every fixture with `resvg::render` (`png_is_resvg_on_any_threads`, `png_parity` for translucent curves, bands, areas, a heatmap, an image and a text box, `png_seams` for thick curves and texts over a tall figure).
- **Timing**: the acetaminophen figures of pkdb_models (3 by 5 plots at 300 dpi, 10500 by 4500 pixels, 1.1 to 2.0 MB) take 1.1 to 1.2 s on one thread and 0.4 to 0.5 s on twenty (a loaded machine, load average about 60 on 20 CPUs). `cargo run --release --features png --example png_timing -- SPEC.json [--dpi 300] [--threads N] [--parity]` times the stages (the SVG, its parsing into the usvg tree, the drawing and the encoding) and with `--parity` compares the pixels with resvg's.
- The `png` of an image element (`image_png`, `encode_png`) is deflated with zlib-rs as well, the backend of flate2 which the png crate shares.

## Performance

Measured on the benchmark figure of the crate:

| operation | time |
|---|---|
| native SVG render | about 1 to 1.5 ms |
| `plot.wasm` render in Node, JSON included | about 5 to 10 ms |
| pick on a prepared figure | about 0.1 ms |
| PNG at 144 dpi | about 15 to 20 ms |
| recoloring the polygons of a drawn figure (`figure.update`, headless Chrome), 20 and 1000 polygons | about 0.2 and 1.2 ms (15 and 23 ms to draw the spec again), 1.2 and 4.1 ms with the CPU throttled 4 times |

`plot.wasm` is 1.48 MB raw and 462 kB gzipped (`gzip -9`), of which the 60 tables of the color maps are 61 kB raw.
