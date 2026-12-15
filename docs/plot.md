# Figures

This page covers `figure/1`, the JSON figure spec of sbmlsim, and its renderer `sbmlsim-plot`: the python package draws a spec to SVG or PNG, and `plot.wasm` draws the same SVG in a web page, bitwise identical on every host.

The renderer also reports the geometry of a figure (its drawn size and, in pixels, its panels, scales and legend entries) and the data point under a pointer (`pick`).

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

- Every object refuses unknown fields, names are snake case, and a field with a default may be absent.
- **Gaps**: in every numeric data array, `null` is a gap: it breaks a line and leaves out a marker or bar. A value the renderer cannot draw is written back as `null`. A column may also be written as base64 doubles, see [Encoded columns](#encoded-columns).
- **Log axes**: a value which is not positive is a gap (as matplotlib masks it) and takes no part in the limits. An error bar end which is not positive is drawn to the lower end of the axis, without a cap.
- **No NaN**: `NaN` and `Infinity` are not JSON and are refused with their path. Write a gap as `null` (`None` in python, and dump with `allow_nan=False`).
- **Colors** are `#rrggbb` or `currentColor` (the text color of the page, see [Drawings](#drawings)); the stops of a color scale are `#rrggbb` only.

### Figure

| field | type | default | meaning |
|---|---|---|---|
| `contract` | text | required | `figure/1` |
| `width`, `height` | number | required | size in pixels, positive, at most 16384; legends and the least panel size can grow it, see [Layout](#layout) |
| `title` | text | none | title above all plots |
| `fonts` | Fonts | see below | font sizes and weights |
| `grid` | Grid | required | the grid of the plots |
| `legend` | LegendSettings | see below | legend settings |
| `legends` | list of FigureLegend | none | further legends outside the grid, see [Legends](#legends) |
| `row_titles` | list of text | none | one title per row (empty for none), centred above the row in the plot title font |
| `drawing` | boolean | false | no paper, cropped to the panels, which span `width` by `height`, see [Drawings](#drawings) |
| `plots` | list of Plot | required | the plots |

`Fonts` holds sizes in points (positive) and weights (`normal` or `bold`):

| field | default | applies to |
|---|---|---|
| `title` | 16 | the figure title |
| `label` | 13 | axis titles; plot titles and color bar labels without their own size |
| `tick` | 11 | tick labels; only those of the x axes when `tick_y` is set |
| `tick_y` | `tick` | tick labels of the y axes and color bars |
| `legend` | 11 | legend labels |
| `plot_title` | `label` | plot titles |
| `colorbar_label` | `label` | color bar labels |
| `colorbar_tick` | `tick_y`, else `tick` | color bar tick labels |
| `title_weight` | `bold` | figure and plot titles |
| `plot_title_weight` | `title_weight` | plot titles |
| `label_weight` | `normal` | axis titles and color bar labels |
| `colorbar_label_weight` | `label_weight` | color bar labels |
| `tick_weight` | `normal` | every tick label |
| `legend_weight` | `normal` | legend labels |
| `legend_family` | `sans` | font family of every legend, `sans` or `monospace` |

`Grid` has `rows` and `columns` (required, 1 to 64) and `wspace` and `hspace` (0.3, not negative), the space between plots as a fraction of a plot. A panel is at least 20 pixels over its span; a grid that cannot give its plots that grows the figure.

`LegendSettings`:

| field | default | meaning |
|---|---|---|
| `scope` | `plot` | `plot` (a legend per plot) or `row` (one per grid row) |
| `position` | `inside` | `inside`, `outside` (right of the plot or row) or `bottom` (one legend below the grid) |
| `loc` | `best` | location of an inside legend: `best`, `upper_right`, `upper_left`, `lower_left`, `lower_right`, `right`, `center_left`, `center_right`, `lower_center`, `upper_center`, `center` (matplotlib's `loc`) |
| `columns` | as many as fit in one row | columns of the `bottom` legend, at least 1 |
| `title` | none | title of the `bottom` legend |

### Plot

| field | type | default | meaning |
|---|---|---|---|
| `id` | text | required | unique |
| `row`, `column` | integer | required | top left grid cell, from 0 |
| `row_span`, `column_span` | integer | 1 | cells spanned, within the grid |
| `title` | text | none | plot title |
| `x`, `y` | Axis | required | x axis and left y axis |
| `y2` | Axis | none | right y axis, selected by `axis: "y2"` |
| `x2` | Axis | none | second x axis on top (matplotlib's `twiny`), linear or log, limits from its `min`/`max` else from `x`; no element is drawn against it |
| `legend` | boolean | true | whether the plot has a legend |
| `legend_loc` | text | none | location inside the panel, as `LegendSettings.loc`; absent, the figure's `loc` |
| `legend_title` | text | none | legend title |
| `legend_columns` | integer | 1 | legend columns, at least 1, filled top down (matplotlib's `ncol`) |
| `legend_anchor` | `[x, y]` | none | anchors the legend at this point in panel fractions by its `legend_loc` (`upper_right` without one), matplotlib's `bbox_to_anchor`; outside 0..1 it reserves room beside the panel and may grow the figure |
| `legend_size`, `legend_weight`, `legend_family` | number, weight, family | the fonts | legend font size, label weight and family |
| `legend_frame` | boolean | true | legend frame and background (matplotlib's `frameon`) |
| `legends` | list of PlotLegend | none | further legends in the panel, see [Legends](#legends) |
| `legend_tuples` | list of text | none | legend groups whose swatch draws the markers of all their elements side by side (matplotlib's `HandlerTuple`) |
| `colorbar` | ColorBar | none | a color bar |
| `colorbars` | list of ColorBar | none | several color bars stacked right of the panel; refused with `colorbar` |
| `declared_legends` | list of list of text | none | the legends the plot may show in some page state, each a list of entry labels; the legend reserves the room of the largest, so the figure keeps its size as entries come and go |
| `legend_swatches` | map of text to Style | none | swatch style per legend group instead of its element's style; a style without `color` takes the entry's color; keys must be legend groups of the plot |
| `aspect` | `equal` or number | none | one y unit `aspect` times as long as one x unit (matplotlib's `set_aspect(adjustable="datalim")`, a decade on log, a category on category axes); the panel keeps its size and the limits widen about their middle |
| `frame` | `{color, width}` | none | draws all four panel sides instead of the axis lines; `color` defaults to the axis line color, `width` to 1 |
| `inset` | `{plot, x, y, width, height}` | none | puts the plot into the panel of plot `plot`, in fractions of that panel from its lower left (matplotlib's `inset_axes`) |
| `legend_order` | list of text | none | legend groups listed first, in this order; the rest follow in order of appearance; an unknown group is ignored, a duplicate refused |
| `elements` | list of Element | required | what the plot draws, in drawing order |

A row legend takes `legend_title`, `legend_columns`, the legend fonts and `legend_frame` from the first plot of its row, and merges the `legend_order` of its plots.

An **inset plot** has its own axes, ticks and legend (always inside) over a white panel. It takes no grid room; its host comes before it in `plots` and is no inset itself. A `best` legend of the host avoids it.

### Axis

| field | type | default | meaning |
|---|---|---|---|
| `label` | text | none | axis label |
| `unit` | text | none | unit shown with the label |
| `scale` | `linear`, `log`, `category` | `linear` | a category axis puts its categories at 0, 1, ... |
| `categories` | list of text | none | category names, required for a category axis and refused otherwise |
| `min`, `max` | number | none | exact ends, `max` above `min`, positive on a log axis |
| `frame` | Range (`low`, `high`) | none | values the axis must hold, margins applied; `low` positive on a log axis |
| `max_decades` | number | 6 | decades shown below the largest value of a log axis, positive |
| `reverse` | boolean | false | reversed direction |
| `grid` | boolean | false | grid lines |
| `label_visible` | boolean | true | show the label |
| `ticks_visible` | boolean | true | show tick labels, and tick marks unless `tick_marks_visible` is set |
| `tick_marks_visible` | boolean | none | show tick marks independently of the labels |
| `line_visible` | boolean | true | show the axis line |
| `tick_rotation` | number | 0 | tick label rotation in degrees |
| `ticks` | list of number | none | tick values (matplotlib's `set_xticks`); finite, positive on log, refused on category axes; ticks outside the limits are not drawn and do not change them |
| `tick_labels` | list of text | none | one label per tick of `ticks`, which it needs |
| `tick_label_color` | color or list of color | none | one color, or one per tick or category |
| `tick_weight` | `normal`, `bold` | `fonts.tick_weight` | tick label weight |
| `label_size` | number | `fonts.label` | axis title size, positive |
| `tick_label_room` | number | none | room in pixels kept for the tick labels, finite, not negative, so the panel keeps its pixels while the labels change (animation frames, no ticks yet); a wider label still grows it, so use `text_width` of the widest label. Absent, the room of the labels drawn |

### Ticks

- **Lines and scripts**: a tick label may hold `\n` (`"0\nfasted"`) and `^{...}` superscripts.
- **Computed labels** follow matplotlib. A log axis writes plain labels (`0.01`, `1`, `100`) unless a labelled tick reaches 1e5 or lies below 1e-3; then `m×10^{n}` and `10^{n}`. A linear axis whose largest tick is at least 1e6 or below 1e-4 divides its labels by that power and shows `×10^{n}` at the axis end (class `sbmlsim-axis-multiplier`); at the end of the bottom axis it has a line of its own, above the axis title. Ticks whose span is short against their values, so that an offset saves at least 4 digits of every label (matplotlib's `ScalarFormatter`), are written above that offset, with the offset at the axis end: ticks from 1 to 1.00000002 are `0` to `2` with `×10^{−8} + 1`, not `1.00000002×10^{0}`. This also applies to a log axis whose span is too short for a ladder. Color bar labels always carry their power.
- **Log tick positions**: with three decades or more, at the decades (every few decades when they do not fit), with minor ticks at 2 to 9; with fewer, a ladder of 1-2-5, 1-3 or 1-2-3-5 per decade with the other integers as minor ticks; a span under about a factor of 2.5 takes linear ticks.
- **Minor ticks** are shorter and thinner, in a group `sbmlsim-ticks`. Grid lines are at the major ticks; given `ticks` are the major ticks.

### Limits

- **Floor at 0**: a linear y axis whose values are all 0 or above (within `1e-6` of the largest magnitude, error bar ends not counted) starts at 0 instead of a 5 % margin. A `min` wins; log axes and plots with a box, violin, polygon(s), heatmap, contour or image on that axis keep the margin.
- **Error bars beyond a limit** of a linear axis are cut there without a cap; one with both ends beyond one limit is not drawn.
- **Markers at an edge** are drawn whole (matplotlib's `clip_on=False`); lines and bands are still cut at the panel. A marker beyond an axis is not drawn.

### Element

An element is one flat object with the common fields and the fields of its `kind`; a field of another kind is refused.

| common field | type | default | meaning |
|---|---|---|---|
| `id` | text | required | unique within the figure |
| `kind` | text | required | one of the kinds below |
| `label` | text | none | legend label |
| `legend` | text | none | legend group; absent, the id when a label is set, else in no legend. One entry per group, which a page toggles |
| `axis` | `y` or `y2` | `y` | y axis; `y2` needs the plot's `y2` |
| `style` | Style | see below | the style |
| `z` | number | 0 (-1 for an image) | drawing order, finite, see [Drawing order](#drawing-order) |
| `coordinates` | `data` or `axes` | `data` | curve, polygon, text, arrow: `axes` positions are panel fractions (matplotlib's `transAxes`) and do not affect the limits |
| `clip` | boolean | true | curve, polygon, text, arrow: `false` draws over the whole figure after the panel (class `sbmlsim-unclipped`), e.g. broken axis slashes |
| `group` | text | none | group in the drawing, see [Drawings](#drawings) |

| kind | fields (default) | draws |
|---|---|---|
| `curve` | `x`, `y`, optional `xerr`, `yerr`, `error_cap` (0), `error_width` (1) | a line and/or markers with error bars, all of the length of `x`, see [Error bars](#error-bars) |
| `band` | `x`, `low`, `high`, optional `median`, `median_z` | a band between two curves with a median line; `median_z` see [Drawing order](#drawing-order) |
| `area` | `x`, `from`, `to` | a filled area between two curves |
| `bar` | `x`, `height`, optional `err`, `horizontal` (false), `width`, `base`, `error_cap` (0), `error_width` (1), `error_color`, `edge_color`, `edge_width` | bars at positions or category indices; `width` in axis units, positive |
| `box` | `positions`, `stats`, optional `width`, `median_color`, `median_opacity`, `whisker_opacity` | box plots, one `stats` per position |
| `violin` | `positions`, `densities` | violins, one `Density` (`values` and `density` of one length) per position |
| `histogram` | `edges`, `counts`, optional `base`, `edge_color`, `edge_width` | `edges` has one more value than `counts` and is not empty |
| `heatmap` | `rows`, `columns`, `values`, `scale`, optional `text`, `x_edges`, `y_edges`, `cells` | a grid of cells colored by a color scale |
| `contour` | `x`, `y`, `values`, `levels`, optional `filled` (false), `scale`, `labels`, `label_size` | contour lines or filled bands |
| `text` | `x`, `y`, `text`, optional `anchor` (`start`), `size`, `weight` (`normal`), `family` (`sans`), `rotation` (0), `baseline`, `box`, `loc` | a text, see [Texts](#texts) |
| `arrow` | `x`, `y`, `x_from`, `y_from`, optional `head` (`filled`), `head_length`, `head_width`, `body`, `shrink` (0), `text`, `size`, `weight`, `anchor`, `baseline` | an arrow from a tail to a head |
| `rule` | `orientation` (`horizontal`, `vertical`), `value` | a line across the plot at `value` of the other axis |
| `polygon` | `paths` | filled polygons, each ring of `[x, y]` pairs with at least 3 points |
| `polygons` | `rings`, `polygon_ids`, `values`, `scale`, optional `missing`, `stroke`, `stroke_width` (0), `pickable` (false) | polygons colored by a value each |
| `image` | `png`, `extent`, optional `origin` (`upper`), `interpolation` (`auto`) | a raster image over a rectangle of the axes |

Details of the kinds:

- **bar**: outlined only by a style `line` whose type is not `none`. The error bars are in `error_color` (matplotlib's `ecolor`), else in the ink of the axes and the titles. `base` (one per bar, matplotlib's `bottom`) stacks bars. `edge_color` and `edge_width` (pixels, not negative; matplotlib's `edgecolor`, `linewidth`) outline every bar, in the element color and the style line width (1) when one is absent.
- **box**: `stats` are `low_whisker <= q1 <= median <= q3 <= high_whisker` and `outliers` (empty). `width` (positive) is in x units (matplotlib's `widths`), on a category axis a share of the slot; absent, half the spacing of the positions. `median_color`, `whisker_opacity` and `median_opacity` (0 to 1) style median and whiskers.
- **histogram**: `base`, `edge_color` and `edge_width` as for bars; neighbouring bins share one outline.
- **heatmap**: `values` has one row per name of `rows`, each of the length of `columns`; `scale` is a ColorScale; `text` has the shape of `values`. Without edges the cells lie on the categories of the axes (a linear axis without categories takes the names of the first heatmap). `x_edges` (one more than the columns, at least 2, finite, strictly monotonic) put the columns on a numeric x axis instead (matplotlib's `pcolormesh`), so the heatmap shares its axis with other plots; `columns` may then be empty or must match. `y_edges` likewise for rows. A pick along an axis of edges reads out `x_low`, `x_high`, `y_low`, `y_high`. `cells` (since 0.91.0) is how a cell shows its value: `square` (the default) fills it in its color; `circle` draws a light grid of the cells and a disc in the color of the value at the centre of each, in the style of R's `corrplot`, whose area is the magnitude of the value on the scale (`magnitude` of the crate): its distance from `center` over the distance of the farther end from it, else its share from `low` to `high` (of the logarithms on a log scale, without `gamma`), held to `0..1`, from no disc to one of 0.9 of the narrower side of the cell. A cell without a value is filled in its color with its text muted, and the text of a disc is light on a dark disc which holds it, else dark, with a thin halo of the background (a stroke of 2.5 pixels painted under the text, since 0.91.1) where it runs off a disc which is not light (a luminance below 0.7). A text which runs off its disc lies on the background in its ink and carries the class `sbmlsim-cell-text-beside` (since 0.91.2), so a page with another background restyles its fill and its halo (see [Semantic classes](#semantic-classes-of-the-svg)).
- **contour**: `x` and `y` are the strictly monotonic column and row coordinates; `values` one row per `y`, a gap no value; `levels` strictly increasing; `scale` a color scale; `labels` one per level (empty for none); `label_size` the `tick` size. Lines are drawn at the levels in their level color (else the element color) with the style line and labelled inline (matplotlib's `contour` and `clabel(inline=True)`). With `filled`, bands between levels are filled in the color of their middle (matplotlib's `contourf`). A corner is above a level when its value is greater (contourpy's `z > level`).
- **arrow**: from (`x_from`, `y_from`) to (`x`, `y`), matplotlib's `annotate`: a style line with a `head` of `open` (`->`), `filled` (`-|>`) or `none` (`-`), `head_length` and `head_width` 0.4 of the `tick` size. With `body` (a width in pixels) a filled arrow (matplotlib's `width`, `headwidth`, `headlength`; head three body widths), shortened by `shrink` (a share of its length) at both ends. An optional `text` at the tail (`size`, `weight`, `anchor`, `baseline`) starts the arrow at the text edge. Without a style color it takes the text color.
- **polygons**: `rings` are the rings of every polygon (each ring at least 3 `[x, y]` points, each polygon at least one ring), filled by the even-odd rule; `polygon_ids` one per polygon, unique; `values` one per polygon, `null` a gap; `missing` the color of a gap, non-finite or non-positive-on-log value (`#d3d3d3`); `stroke` the outline color (absent, each polygon's own fill); `stroke_width` in pixels, 0 for none. The element takes no cycle color; its swatch is the middle scale color. A pick answers `index`, the id as `label`, and `value`. A page recolors a drawn figure without a new layout (`figure.update`, `plot.colors`, see [JavaScript](javascript.md#draw-a-figure)); the polygons of a `pickable` element are buttons there.
- **image**: `png` is the base64 of a PNG (standard alphabet with padding, at most 64 Mpx); `extent` is `[x0, x1, y0, y1]`, finite, each pair of two different values; `origin` `upper` puts the first row at `y1`, `lower` at `y0`; `interpolation` is `auto`, `smooth` or `nearest` (`auto` uses square pixels when enlarged three times or more). As matplotlib's `imshow`, it is stretched over its extent, the axes stick to its edges, it takes the style `opacity` and lies under the other elements. The plot `aspect` keeps its proportions. It takes no cycle color and has no swatch and no pick. `image_png(pixels)` in python gives the `png` of an RGB or RGBA array `(rows, columns, 3 or 4)`, first row on top, of integers 0 to 255 or numbers 0 to 1.

### Error bars

- **Errors**: `xerr`, `yerr` of a curve and `err` of bars are an array or `{"low": [...], "high": [...]}`: errors below and above every value, not negative, of the length of the values. A `null` side is not drawn; a side of 0 has its cap at the value. A pick answers `yerr_low` and `yerr_high`.
- **Caps**: `error_cap` (not negative) is matplotlib's `capsize`, so a cap is `2 * error_cap` pixels long; 0 draws none. `error_width` (not negative) is the line width of bars and caps (matplotlib's `elinewidth`).
- **Layers**: within one `z`, fills are drawn first, then the error bars of every curve, then lines, markers and every other element, as matplotlib does. No fill covers an error bar of the same `z`, and no error bar covers a line or marker of the same or a higher `z`.
- **SVG**: the error bars are a second group of the curve (class `sbmlsim-errors`, before the curve group) with its `data-element` and `data-legend`; `:not(.sbmlsim-errors)` selects the curve itself. Inside a `group` they stay in its `<g class="sbmlsim-group">`. An unclipped or axes-coordinate curve draws them with its markers.

### Texts

- **Fields**: `size` (positive, default the `tick` size); `weight` `normal` or `bold`; `family` `monospace` measures 0.6 of the size per character (so padded table columns align) and draws a monospace stack in the SVG, Noto Sans Mono in the PNG. `rotation` in degrees counterclockwise, anchored by the rotated box. `baseline` is `baseline`, `center`, `top` or `bottom` (absent, centred).
- **`box`** draws a box behind the text (matplotlib's `bbox`): `fill` white or `none`, `opacity` (1), `edge` (none), `edge_width` (1), `padding` (0.3 font sizes), `style` `square` (default) or `round`.
- **`loc`** (a legend location but `best`, without `x` and `y`) puts the text in a white box with a black edge in that panel corner (matplotlib's `AnchoredText`).
- **Scripts**: every text draws `_{...}` as a subscript and `^{...}` as a superscript.
- **Spaces** are kept: runs and ends are written as no-break spaces.
- **Lines**: every text (titles, axis labels, legend labels, text elements, color bar labels) may hold `\n`, lines 1.2 font sizes apart; the layout makes room for them. Heatmap cell texts stay one line.
- **Wrapping**: figure, row and plot titles wider than their room wrap at spaces (a too-long word breaks between characters). A `bottom` legend or a `top`/`bottom` figure legend wider than the figure wraps its labels; other legends grow the figure instead. The SVG, PNG and wasm renderer break the same lines.

### Style

| field | default | meaning |
|---|---|---|
| `color` | the cycle by element position | element color |
| `opacity` | 1 | 0 to 1 |
| `line` | `{"type": "solid", "width": 2}` | `type` `solid`, `dashed`, `dotted`, `dashdot` or `none`; `width` in pixels, not negative; a bar has no default line |
| `marker` | `type` `none` | see below |
| `fill` | none | `color` and `opacity` (1) |

`marker` has:

- `type`: `none`, `circle`, `square`, `triangle`, `diamond`, `cross`, `plus`, `x`, `triangle_down`, `triangle_left`, `triangle_right`, `star`, `x_filled`, `plus_filled`, `pentagon`, `hexagon`, `thin_diamond`, `octagon`, `tri_down`, `tri_up`, `tri_left`, `tri_right` (matplotlib's `^`, `D`, `+`, `x`, `v`, `<`, `>`, `*`, `X`, `P`, `p`, `h`, `d`, `8`, `1`, `2`, `3`, `4`)
- `size` (6), `edge_width` (1)
- `fill` and `edge` colors, absent the element color; `fill` `none` is a hollow marker
- `fill_style` (`full`, `left`, `right`, `bottom`, `top`; matplotlib's `fillstyle`), which half `fill` fills, and `fill_alt` (a color or `none`, the default; matplotlib's `markerfacecoloralt`), the other half

Markers have matplotlib's shapes and sizes. Line markers (`plus`, `x`, `tri_*`) have no fill.

### Color scales

A `ColorScale`:

| field | default | meaning |
|---|---|---|
| `name` | none | a matplotlib color map, see below; refused with `stops` |
| `stops` | none | a color map of colors at positions, see below; a scale has `name` or `stops` |
| `low`, `high` | required | value range; `high` above `low`, or equal to a finite `low` (a scale of one value) |
| `center` | none | value at the middle of a diverging map, between `low` and `high` |
| `log` | false | log scale; `low` positive |
| `gamma` | none | matplotlib's `PowerNorm`, positive, not with `log` or `center` |
| `start`, `end` | 0, 1 | part of the map the values take, `0 <= start < end <= 1` |

Values from `low` to `high` take the part `start..end` of the map; values beyond an end take its color. E.g. `end: 0.85` leaves out the lightest colors of viridis. A scale of one value colors everything with the middle color, and its bar shows one tick.

`stops` is `[[0.0, "#rrggbb"], [0.3, "#rrggbb"], ..., [1.0, "#rrggbb"]]`, as matplotlib's `LinearSegmentedColormap.from_list`: at least two stops, first at 0, last at 1, positions not decreasing (equal positions are a step).

The names are matplotlib's sequential and diverging maps in lower case, each also reversed as `<name>_r` (`COLOR_SCALES` in Rust and python); a name in matplotlib's case (`Blues`) is refused with a hint:

| group of matplotlib | names |
|---|---|
| perceptually uniform sequential | `viridis`, `plasma`, `inferno`, `magma`, `cividis` |
| sequential | `greys`, `purples`, `blues`, `greens`, `oranges`, `reds`, `ylorbr`, `ylorrd`, `orrd`, `purd`, `rdpu`, `bupu`, `gnbu`, `pubu`, `ylgnbu`, `pubugn`, `bugn`, `ylgn` |
| sequential (2) | `binary`, `gist_yarg`, `gist_gray`, `gray`, `bone`, `pink`, `spring`, `summer`, `autumn`, `winter`, `cool`, `wistia`, `hot`, `afmhot`, `gist_heat`, `copper` |
| diverging | `piyg`, `prgn`, `brbg`, `puor`, `rdgy`, `rdbu`, `rdylbu`, `rdylgn`, `spectral`, `coolwarm`, `bwr`, `seismic`, `berlin`, `managua`, `vanimo` |

Each map is the 256 colors of matplotlib's lookup table, so a value gets the color matplotlib gives it.

`color_scale(name, low, high, values, center=None, log=False, start=0.0, end=1.0, gamma=None)` in python gives the `#rrggbb` of values on a scale; `name` is a name of `COLOR_SCALES` or stops, a list of `(position, "#rrggbb")`. It raises `ValueError` for an unknown name, invalid stops, a part outside `0 <= start < end <= 1` and a `gamma` which is not positive.

`series_color(index, count)` gives the `#rrggbb` the renderer gives the element `index` of the `count` cycled elements of a plot without a colour of their own (curves, bars, bands and areas), the ramp of sbmlsim-web by their position among them, so another element can take the colour of one of them, e.g. the prediction band of a band of the cycle in sbmlsim (since 0.82.0).

`text_width(text, size, bold=False, family="sans")` in python gives the width in pixels of a text at `size` px (Inter Regular or Bold, or `monospace`), exactly as the layout measures it; a multi-line text is as wide as its widest line.

### Color bars

| field | default | meaning |
|---|---|---|
| `scale` | required | the ColorScale |
| `label` | none | label |
| `ticks` | computed from the scale | tick values, between `low` and `high` |
| `tick_labels` | the tick numbers | one label per tick, needs `ticks` (but see `categorical`) |
| `categorical` | false | one band per integer from `low` to `high`, see below |
| `marks` | none | lines across the bar, each `{"value", "color", "width"}`, see below |
| `placement` | `right` | `right`, `top`, `bottom`, `inset`, `strip` or `panel`, see below |
| `loc` | `upper_right` | location of an `inset` bar, a legend location but `best`; refused for other placements |
| `length` | 1 (inset 0.5) | length as a share of what the bar runs along, above 0, at most 1 (matplotlib's `shrink`), centred |
| `thickness` | 12 pixels | thickness, positive |
| `extend` | `neither` | `neither`, `min`, `max`, `both` (matplotlib's `extend`): end triangles |
| `rows` | 1 | a `right` bar spans that many grid rows from its plot's row |
| `tick_side` | above a bar above a row, else below | `top` or `bottom`: side of ticks, labels and label of a horizontal bar (matplotlib's `ticklocation`) |

- **Categorical**: both ends integers, a linear scale, at most 256 bands; ticks at the middle of their bands. `tick_labels` may stand without `ticks`, one per band (`high - low + 1`).
- **Marks**: lines at scale values (matplotlib's `cbar.ax.axhline`), black and 2 pixels by default, under the outline.
- **Placements**:
    - `right`: vertical right of the panel; `length` is a share of the panel height.
    - `top`: horizontal above the panels of the row, centred, ticks and label above (matplotlib's `location="top"`); `length` is a share of the row. One per row.
    - `bottom`: horizontal below the panels and axes of the row (matplotlib's `location="bottom"`). One per row.
    - `inset`: horizontal inside the panel at `loc`, ticks and label below; `length` is a share of the panel width. A `best` legend avoids it.
    - `strip`: the colors along the top of the panel, `thickness` high (0.03 of the panel by default), no ticks, labels or outline. A `best` legend avoids it.
    - `panel`: vertical in place of the panel, which draws nothing else: a figure of a color bar alone.

### Legends

- **Inside**: a legend goes to its plot's `legend_loc`, else the figure's `loc`, `LEGEND_INSET` (6 pixels) from the panel edges. A row legend uses its rightmost plot with a legend. A legend that does not fit goes outside.
- **`best`** takes the first of matplotlib's nine locations whose frame covers no data (lines, markers, error bars, bars, texts, bands, areas, polygons, boxes, arrows, heatmaps, contours, images), also avoiding inset plots, inset and strip color bars and earlier legends. Without one it goes outside, right of its plot or row. An inset plot's legend stays at its least bad location.
- **Outside**: a legend right of a plot or row widens the figure, and one taller than its row heightens it; panels keep their size.
- **Bottom**: one legend below the grid (matplotlib's `fig.legend(loc="lower center")`) with the entries of all plots merged, in `columns` columns, centred, `LEGEND_GAP` (10 pixels) below the grid, with the settings' `title`. Plots then have no legends of their own.
- **PlotLegend** (`legends` of a plot, matplotlib's `ax.add_artist`): `groups` (required; they leave the plot legend), `title`, `loc` (`best`), `anchor` (as `legend_anchor`), `columns`, `family`, `size` (positive), `weight` (labels only) and `frame` (true).
- **FigureLegend** (`legends` of the figure): `groups` (required; taken out of all plot legends), `position` (required), `title`, `columns`, `family`, `size`, `weight`, `frame` (true) and `column`. `position` is `right` (right of the grid at its top), `bottom` (below the grid) or `top` (below the figure title; without `columns`, as many as fit). Legends of one side stack. `column` centres a `top` or `bottom` legend on that grid column.

### Layout

- `width` and `height` are the size before legends or the least panel size grow it, see [Legends](#legends) and the Grid.
- An axis with hidden tick labels and marks takes no room for them.
- The SVG has the grown size as `width`, `height` and `viewBox`, the PNG that size times `dpi / 72`, and the geometry reports it. Size a page container from the geometry, not from the spec.

### Drawing order

- **`z`** (matplotlib's `zorder`): elements are drawn by increasing `z`, left and right axis together; on a tie, left axis first, each in spec order. Error bars are layered within a `z`, see [Error bars](#error-bars).
- **`median_z`** draws the band's median line at this `z` while the area keeps the band's `z`, e.g. all band areas at `z` -0.5 below all lines and medians at 0. The median is a second group of the band (class `sbmlsim-median`) with its `data-element` and `data-legend`; a pointer on it picks the band. Without a median it draws nothing.
- **Picks** follow the drawing: of equally near points, the element drawn last wins.

### Drawings

A figure can be a technical drawing, a schematic or a map.

- **`currentColor`**: every color but the stops of a color scale may be `currentColor`. The SVG writes it as is (swatches and markers included), so the element takes the page's text color, light or dark, without a stylesheet. `colors` of a `polygons` element answers `currentColor` for a gap whose `missing` it is. A PNG draws it as `#1b1f24`.
- **`drawing: true`** draws no paper (transparent SVG background) and crops the figure to the union of the panels, laid out to be `width` by `height`. A plot whose axes draw nothing (`label_visible`, `ticks_visible`, `line_visible` false) has a panel of exactly `width` by `height` at `(0, 0)`, one pixel per unit for axes from 0 to `width` and 0 to `height`. The figure title and everything outside the panels is not drawn. A PNG is on white.
- **Groups**: elements of a plot with the same `group` are drawn in one `<g class="sbmlsim-group" data-element="<group>">` at the place of the first of them, so a page can open a region as a whole ([sbmlsim-web](https://github.com/matthiaskoenig/sbmlsim-web) keys regions by it). Each element keeps its own `<g data-element="<id>">` with its legend, pick and state. A group is not empty, lies in one plot, is no element id, and holds no unclipped element.

### Encoded columns

A column (an array of numbers in which `null` is a gap) may also be written as `{"f64": "<base64>"}`: the base64 (RFC 4648, standard alphabet, `=` padding, no line breaks) of its IEEE 754 binary64 doubles in little endian order. This is about 10.7 bytes per value, against 17 to 24 for decimal text.

```json
{"id": "c", "kind": "curve", "x": {"f64": "AAAAAAAAAAAAAAAAAADwPw=="}, "y": [0.5, null]}
```

- **Exact**: every finite double reads back bit for bit.
- **Gaps**: a non-finite value is a gap. Writers write the quiet NaN `0x7ff8000000000000`.
- **Where**: `x`, `y`, `xerr`, `yerr` of a curve; `x`, `low`, `high`, `median` of a band; `x`, `from`, `to` of an area; `x`, `height`, `base`, `err` of bars; `positions` of boxes and violins and `values`, `density` of a violin density; `edges`, `counts`, `base` of a histogram; every row of `values` of a heatmap and contours, and their `x_edges`, `y_edges`, `x`, `y`; `values` of polygons. A two-sided error encodes per side (`{"low": {"f64": "..."}, "high": [...]}`). Both forms mix freely; other numeric fields stay plain JSON.
- **Refused**: another key than `f64`, invalid base64, or bytes which are no whole doubles, with the element path (``plots[0].elements[0]: `f64` holds 7 bytes, which are no whole doubles of 8 bytes``).
- **Writers**: `Chart.to_json` and `Chart.save("*.json")` encode curve, band and area columns of at least 64 values (`sbmlsim_core.chart.DENSE_COLUMN_LENGTH`); `Chart.spec()` gives arrays. `plain_spec` decodes a whole spec, `column_values` gives a column as a numpy array and `encode_column` encodes one, see [Charts](chart.md). In JavaScript, `columnValues` of `sbmlsim-core/plot` gives a `Float64Array`. The renderer writes arrays.

### Errors

A refused spec is reported as `path: what is wrong`, e.g. `plots[0].elements[1].y: 3 values, x has 4`, `plots[0].x.categories: a category axis needs categories` or `contract: expected figure/1, got ...`. Besides the shapes above:

- plot ids and element ids (across all plots) are unique; a plot lies in the grid
- an element on `y2` needs the axis
- colors are `#rrggbb` or `currentColor`; a marker fill may be `none`, `fill_alt` a color or `none`
- a `legend_swatches` key is a legend group of its plot
- opacities lie in 0..1; widths and sizes (`error_width`, `error_cap` included) are not negative; box `width`, `fonts.plot_title` and text `size` are positive; `legend.columns` is at least 1
- `aspect` is `equal` or positive
- `colorbar` or `colorbars`, not both; a scale has `name` or `stops`, not both, and valid stops (`plots[0].colorbar.scale.stops[1]: the last stop must be at 1`)
- a color bar: ticks and marks within the scale, as many tick labels as ticks, inset `loc` not `best`, `length` in (0, 1], `thickness` positive, one bar above a row (`plots[1].colorbar.placement: row 0 has a bar above it already, plots[0].colorbar.placement`)
- an axis with `ticks` is no category axis; ticks finite (positive on log) and as many as `tick_labels`, which need them
- heatmap edges as above, with `values` and `text` following them (`plots[0].elements[0].values[1]: 2 values, x_edges gives 3`)
- a `group` is not empty, lies in one plot (`plots[1].elements[0].group: group `pump` is in plot `map` already`), is no element id, and has no unclipped element

## Semantic classes of the SVG

The SVG carries plain light-theme presentation attributes and no `var()`, so renderers outside a browser (cairosvg, Inkscape) read it. A page restyles it through the classes and attributes below. This list is the styling contract: it is exhaustive, `figure/1` writes no other class or `data-` attribute, and none is renamed or removed within the contract.

| class or attribute | on | what it is |
|---|---|---|
| `sbmlsim-figure` | root `<svg>` | the figure |
| `sbmlsim-figure-title` | `<g>` | figure title |
| `sbmlsim-plot`, `data-plot="<id>"` | nested `<svg>` | a plot, its canvas |
| `charton-background` | `<g>` | panel background |
| `charton-title` | `<g>` | plot title |
| `charton-plot` | `<g>` | the panel the data is drawn in, clipped to it (widened by the reach of markers at an edge, see [Limits](#limits)) |
| `charton-grid` | `<g>` | grid lines |
| `charton-axis` with `charton-axis-x`, `charton-axis-y` or `charton-axis-y2`, `data-axis="x"`, `"y"` or `"y2"` | `<g>` | an axis |
| `charton-axis-line`, `charton-tick`, `charton-tick-label`, `charton-axis-title` | `<g>` | axis line (absent with `line_visible` false), ticks, tick labels and title |
| `sbmlsim-element sbmlsim-<kind>`, `data-element="<id>"`, `data-legend="<group>"` | `<g>` | an element of kind `<kind>` (`curve`, `band`, `area`, `bar`, `box`, `violin`, `histogram`, `heatmap`, `text`, `rule`, `polygon`, `polygons`); `data-legend` when in a legend group |
| `data-index="<k>"`, `data-polygon="<id>"` | `<path>` | polygon `k` of a `polygons` element and its id |
| `sbmlsim-group`, `data-element="<group>"` | `<g>` | a group of elements, holding their groups |
| `sbmlsim-element sbmlsim-band sbmlsim-median`, `data-element="<id>"`, `data-legend="<group>"` | `<g>` | the median of a band at its own `median_z` |
| `sbmlsim-element sbmlsim-curve sbmlsim-errors`, `data-element="<id>"`, `data-legend="<group>"` | `<g>` | the error bars of a curve, see [Error bars](#error-bars) |
| `charton-mark` with `charton-mark-path`, `charton-mark-polygon`, `charton-mark-point` or `charton-mark-text` | `<g>` | marks of an element: lines, filled shapes, markers, texts |
| `sbmlsim-legend`, `data-plot="<id>"` or `data-row="<n>"` | `<g>` | a legend of a plot or grid row |
| `sbmlsim-legend-frame` | `<rect>` | legend frame |
| `sbmlsim-legend-entry`, `data-legend="<group>"` | `<g>` | a legend entry, of a `sbmlsim-legend-swatch` and a `sbmlsim-legend-label` |
| `sbmlsim-colorbar` | `<g>` | a color bar, with `sbmlsim-colorbar-ticks`, `sbmlsim-colorbar-tick-labels`, `sbmlsim-colorbar-label` and `sbmlsim-colorbar-marks`; also `sbmlsim-colorbar-top` (drawn after the plots), `sbmlsim-colorbar-bottom` or `sbmlsim-colorbar-inset` by placement |
| `sbmlsim-contour-line`, `sbmlsim-contour-band`, `sbmlsim-contour-label` | `<path>`, `<g>` | contour lines, filled bands and labels |
| `sbmlsim-arrow`, `sbmlsim-arrow-head` | `<path>` | arrow line or body, and head |
| `sbmlsim-image-raster` | `<image>` | the raster of an image element, in its group `sbmlsim-image` |
| `sbmlsim-text-box` | `<rect>` | box of a text |
| `sbmlsim-unclipped` | `<g>` | the unclipped part of an element, with its `data-element` |
| `sbmlsim-frame`, `sbmlsim-inset-panel` | `<rect>` | panel frame and white inset panel |
| `sbmlsim-row-title` | `<g>` | row title |
| `sbmlsim-axis-multiplier` | `<g>` | the `×10^n` multiplier of an axis and its offset (`×10^n + c`), inside its axis group |
| `sbmlsim-legend-title` | `<text>` | legend title; the legend below the grid is a `sbmlsim-legend` with `data-figure="legend"` |
| `sbmlsim-error` | `<text>` | message of a plot the renderer could not draw, in place of its marks |
| `sbmlsim-cell-text-beside` | `<text>` | the text of a cell of a heatmap with `cells: circle` which runs off its disc and lies on the background, dark with a halo of the background (`fill`, `stroke`); a text held by its disc and the muted text of a cell without a value carry none (since 0.91.2) |

A marker is a `<use href="#<plot>-marker-<k>" x="..." y="...">` per glyph piece inside the `charton-mark-point` group, with the style `opacity`; the piece (`<circle>`, `<rect>` or `<path>` at the origin) is defined once in `<defs>` per plot. Legend swatches draw their markers in place.

The gradient of a color bar is a `<linearGradient>` with id `<plot>-colorbar` for the first bar and `<plot>-colorbar-<k>` for bar `k` of `colorbars` (from 0). A categorical bar has one `<rect>` per integer, bottom up, instead.

Coordinates have at most two decimals; a primitive with a non-finite coordinate is not written.

A page toggles the elements of a legend group (same `data-legend`) by clicking its entry. `attachFigure` and `hydrateFigures` (see [JavaScript](javascript.md#interactive-figures)) do so and add the following, which the SVG of `figure/1` does not contain:

| class or attribute | on | what it is |
|---|---|---|
| `sbmlsim-hidden` | `[data-element]` | in a hidden legend group (`display: none`) |
| `sbmlsim-selected` | `[data-element]` | in the selected legend group |
| `sbmlsim-dimmed` | `[data-element]` | another group is selected; drawn at a quarter of its opacity |
| `role="button"`, `tabindex="0"`, `aria-pressed` | `.sbmlsim-legend-entry[data-legend]` | a toggle button; `aria-pressed="true"` means its group is shown |
| `role="button"`, `tabindex="0"`, `aria-label` | `[data-polygon]` of a `pickable` `polygons` element | a button named by its id; click, Enter or Space fires `sbmlsim-pick` on the container with `{element, polygon, index}` |
| `sbmlsim-tooltip` | `<div>` in the container | read-out of the point under the pointer, `role="status"` |
| `sbmlsim-figure-style` | `<style>` (an id) | the stylesheet of these classes, injected once per document |
| `data-figure="<key>"`, `data-figure-spec="<key>"`, `data-figure-spec-src="<url>"`, `data-hydrated` | `<figure>`, `<script type="application/json">`, `<figure>`, `<figure>` | a figure of a static report: the container of the inline SVG, its spec inline or by URL, and the mark of an attached figure |

Keyboard on a legend entry: Enter or Space toggles its group, Shift+Enter selects it, Escape clears the selection. A click on a data point or curve line selects its group; a second click clears it. The spec script must be a direct child of its `figure[data-figure]`, with `</` written as `<\/`.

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

- `render_svg`, `render_png`, `figure_geometry` and `pick` take the spec JSON and raise `ValueError` with the path and message of an invalid spec. `render_png` raises `RuntimeError` for a figure which cannot be rasterized (over 64 Mpx).
- **Geometry**: `width` and `height` are the drawn size (see [Layout](#layout)); `plots` has per plot its `id`, panel `rect` (`x`, `y`, `width`, `height` in pixels) and `x`, `y`, `y2` scales (`kind`, `low`, `high`, `reverse`); `legend_entries` has per entry its `legend` group, `owner` (a plot id, `row:<n>`, or `figure` for the legend below the grid) and `rect`.
- **Pick**: a hit has `plot`, `element`, `legend`, the `index` of the point (of a heatmap cell, in row order), the `values` at the point in data units (`x`, `y`, `xerr`, `yerr` of a curve, `low`, `high`, `median` of a band, the five numbers of a box, `value` of a heatmap cell, and so on) and `label` (`row / column` for a heatmap cell). A curve with a line is also picked along its segments, answering the nearer end.
- `sbmlsim_core.plot_wasm()` gives the bytes of `plot.wasm`, for pages which inline everything.

The chart builder `sbmlsim_core.chart` builds specs from numbers, quantities and arrays, see [Charts](chart.md).

## JavaScript

`js/plot.mjs` (the export `sbmlsim-core/plot`) loads `plot.wasm`; see the [JavaScript page](javascript.md#draw-a-figure) and `js/README.md`:

```js
import { loadPlot } from "sbmlsim-core/plot";

const plot = await loadPlot(new URL("./plot.wasm", import.meta.url)); // or its bytes or a WebAssembly.Module
const svg = plot.render(spec);
const figure = plot.prepare(spec);          // parsed and laid out once
canvas.onpointermove = (e) => show(figure.pick(e.offsetX, e.offsetY));
figure.dispose();
```

`loadPlot` takes a URL, a path (Node), the bytes of `plot.wasm` or a compiled `WebAssembly.Module`. A prepared figure answers `svg()`, `geometry()` and `pick(x, y, radius)` without parsing again. A refused spec raises a `PlotError` with `path: what is wrong` and the `Plot` stays usable; after a panic or trap every call throws and `loadPlot` gives a new instance.

## The module and its ABI

`plot.wasm` targets `wasm32-wasip1` and exports a C ABI like `compiler.wasm`: `allocate`, `render`, `geometry`, `pick`, `colors` (the fills of a `polygons` element), `deallocate`, and `prepare`, `render_prepared`, `geometry_prepared`, `pick_prepared`, `release` for prepared figures. The contract is documented in `crates/plot-wasm/src/lib.rs`.

## PNG

PNG is drawn natively only (the crate feature `png`, enabled in the python package).

- The SVG is rasterized with resvg at `dpi / 72` times the drawn size, as opaque RGB on white.
- **Fonts**: the binary embeds Inter, Noto Sans Mono (`monospace`) and Noto Sans Math (operators and arrows Inter lacks, such as `⋅` in `mg⋅l⁻¹`), so a PNG does not depend on the machine's fonts. Notices are in `THIRD_PARTY.md`.
- **Limit**: at most 64 Mpx (`64 * 1024 * 1024` pixels); larger is refused with a `RuntimeError` naming the size.
- **Threads**: `render_png`, `Chart.png` and `Chart.save` take `threads` (at least 1); without it, `SBMLSIM_CORE_PNG_THREADS` bounds the threads, else every CPU is used. Pass 1 in a process pool. In the crate: `render_png_threads`, `PNG_THREADS_VARIABLE`. The pixels and bytes are the same on any number of threads.

## Performance

Measured on the benchmark figure of the crate:

| operation | time |
|---|---|
| native SVG render | about 1 to 1.5 ms |
| `plot.wasm` render in Node, JSON included | about 5 to 10 ms |
| pick on a prepared figure | about 0.02 to 0.04 ms |
| PNG at 144 dpi | about 15 to 20 ms |
| recoloring the polygons of a drawn figure (`figure.update`, headless Chrome), 20 and 1000 polygons | about 0.2 and 1.2 ms (15 and 23 ms to draw the spec again) |

`plot.wasm` is 1.48 MB raw and 462 kB gzipped.
