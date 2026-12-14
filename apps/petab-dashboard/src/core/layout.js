// The layout of a plot of the report in its card or in the full window. The builders of
// sbmlsim-fitplots lay a figure out for a page of a report; here it is drawn at the width of its
// box, so its text keeps its size: the panels of a grid of panels flow into the columns which
// fit, with the axis labels on the outer panels as the builders put them, and a legend at the
// right of a narrow figure moves below it.

/** The least width of a panel of a grid in a card, in pixels. */
const PANEL_WIDTH = 300;

/** Below this width a legend at the right of the figure goes below it. */
const NARROW = 560;

/** A figure wider than this takes a card of the whole row of the grid. */
const WIDE = 900;

/** A figure of its own (no grid of panels) is laid out at no less than this share of the width
 * of its builder, so its labels have their room: a narrower box scales it down. */
const LEAST_SHARE = 0.7;

/** In the full window a panel is at most this many times as tall as the builder draws it. */
const TALLEST = 1.25;

/** Whether the plots of a spec are a grid of single panels in their order, which can flow. */
function flows(spec) {
  const plots = spec.plots ?? [];
  return plots.length >= 2 && plots.every((p) => (p.row_span ?? 1) === 1 && (p.column_span ?? 1) === 1);
}

/**
 * Which axes the panels of a grid share, whose ticks the builder shows on the outer panels only
 * (the parameters of the panels of the sensitivity in a row): the ticks of `y` where only the
 * panels of the first column show them, of `x` where only the panels of the last row do.
 */
function sharedTicks(spec) {
  const shows = (axis) => axis?.ticks_visible !== false;
  const last = spec.grid.rows - 1;
  const inner = (outer, axis) => {
    const others = spec.plots.filter((plot) => !outer(plot));
    return others.length > 0 && others.every((plot) => !shows(plot[axis])) && spec.plots.filter(outer).every((plot) => shows(plot[axis]));
  };
  return { x: inner((plot) => plot.row === last, "x"), y: inner((plot) => plot.column === 0, "y") };
}

/** Whether a figure takes a card of the whole row: a grid of panels, or a wide figure. */
export function spansRow(spec) {
  return flows(spec) || spec.width > WIDE;
}

/** The columns of the panels of a grid in the full window: the largest panels of their shape,
 * and few empty cells. */
function windowColumns(spec, width, height) {
  const n = spec.plots.length;
  const shape = spec.width / spec.grid.columns / (spec.height / spec.grid.rows);
  let best = 1;
  let size = -Infinity;
  for (let columns = 1; columns <= n; columns += 1) {
    const rows = Math.ceil(n / columns);
    // the width of the largest panel of the shape of the builder's which fits in a cell, less
    // for the cells a grid leaves empty
    const fits = Math.min(width / columns, (height / rows) * shape) * Math.sqrt(n / (rows * columns));
    if (fits > size + 0.5) {
      size = fits;
      best = columns;
    }
  }
  return best;
}

/**
 * The spec of a figure laid out for its box.
 *
 * @param {object} spec the spec of the builder, which stays as it is
 * @param {object} box
 * @param {number} box.width the width of the figure, without the legends which grow it
 * @param {number} [box.height] the height of the full window
 * @param {boolean} [box.expanded] whether the figure fills the full window, `width` by `height`
 * @param {boolean} [box.titled] whether the figure keeps its title, which the head of its card or
 *   of the full window shows
 * @param {boolean} [box.narrow] whether a legend at the right goes below, for a narrow box
 * @returns {object} the spec
 */
export function layoutSpec(spec, { width, height, expanded = false, titled = false, narrow = width < NARROW }) {
  const least = expanded || flows(spec) ? 0 : LEAST_SHARE * spec.width;
  const out = { ...spec, width: Math.round(Math.max(width, least)) };
  if (!titled) delete out.title;
  if (expanded) out.height = Math.round(Math.min(height, (width / (spec.width / spec.height)) * TALLEST));
  if (flows(spec)) {
    const n = spec.plots.length;
    const columns = expanded ? windowColumns(spec, width, height) : Math.max(1, Math.min(n, Math.floor(width / PANEL_WIDTH)));
    const rows = Math.ceil(n / columns);
    out.grid = { ...spec.grid, rows, columns };
    const shape = spec.width / spec.grid.columns / (spec.height / spec.grid.rows);
    if (expanded) out.height = Math.round(Math.min(height, ((rows * width) / columns / shape) * TALLEST));
    else out.height = Math.round((spec.height / spec.grid.rows) * rows);
    const shared = sharedTicks(spec);
    out.plots = spec.plots.map((plot, k) => {
      const [first, last] = [k % columns === 0, k + columns >= n];
      return {
        ...plot,
        row: Math.floor(k / columns),
        column: k % columns,
        x: { ...plot.x, label_visible: last, ...(shared.x ? { ticks_visible: last } : {}) },
        y: { ...plot.y, label_visible: first, ...(shared.y ? { ticks_visible: first } : {}) },
      };
    });
  }
  if (narrow && spec.legends) {
    out.legends = spec.legends.map((legend) => (legend.position === "right" ? { ...legend, position: "bottom" } : legend));
  }
  return out;
}

/**
 * The spec of a figure laid out so that the figure with its legends is as wide as its box (and in
 * the full window as high): the legends outside the plots grow a figure beyond its size, which
 * is then less by them.
 *
 * A builder which places texts by their size in pixels lays its figure out for its own width,
 * which they do not fit at another: with its `build`, the figure is built again for the width it
 * is drawn at, the one of `layoutSpec`, so it is laid out for that width (at no less than its
 * share of the width of its builder, as any other).
 *
 * @param {object} spec the spec of the builder
 * @param {object} box the box of `layoutSpec`
 * @param {{geometry: (spec: object) => {width: number}}} plot the renderer
 * @param {((width: number) => object)|null} [build] the spec of the builder for a width
 * @returns {object} the spec
 */
export function sizeFigure(spec, box, plot, build = null) {
  if (build) {
    // the legends stay where the box puts them, which the width drawn at would move
    const at = (width) => sizeFigure(build(width), { narrow: box.width < NARROW, ...box, width }, plot);
    const { width } = layoutSpec(spec, box);
    const sized = at(width);
    // a figure narrowed for legends outside it is built again for the width it is drawn at
    return sized.width === width ? sized : at(sized.width);
  }
  const first = layoutSpec(spec, box);
  const drawn = plot.geometry(first);
  const wider = drawn.width - first.width;
  // in the full window the legends below grow the figure beyond the height of the window
  const taller = box.expanded ? drawn.height - first.height : 0;
  if (wider <= 0.5 && taller <= 0.5) return squared(first, box, plot);
  // the legends stay where the box puts them, which a figure narrowed by them would move below
  const sized = layoutSpec(spec, {
    narrow: box.width < NARROW,
    ...box,
    width: Math.max(160, box.width - Math.max(0, wider)),
    ...(box.expanded ? { height: Math.max(160, box.height - Math.max(0, taller)) } : {}),
  });
  return squared(sized, box, plot);
}

/**
 * The spec of a single plot of equal axes (the correlations) with a square panel, which its
 * square matrix fills: a panel of another shape widens the limits of one axis, whose line then
 * runs past the matrix. The figure is lower where its panel is higher than wide, and narrower
 * where it is wider than high: in a card no higher than the builder draws it, so a few
 * parameters keep their cells of the builder, in the full window no higher than the window.
 *
 * @param {object} spec the spec laid out for its box
 * @param {object} box the box of `layoutSpec`
 * @param {{geometry: (spec: object) => {plots: {rect: {width: number, height: number}}[]}}} plot the renderer
 * @returns {object} the spec
 */
function squared(spec, box, plot) {
  if (flows(spec) || spec.plots?.length !== 1 || spec.plots[0].aspect !== "equal") return spec;
  const highest = box.expanded ? box.height : spec.height;
  let out = spec;
  // the margins of the labels hardly depend on the size: a second step takes up what is left
  for (let step = 0; step < 3; step += 1) {
    const { rect } = plot.geometry(out).plots[0];
    const excess = rect.width - rect.height;
    if (Math.abs(excess) < 0.5) break;
    if (out.height + excess > highest) out = { ...out, width: Math.round(out.width - excess) };
    else out = { ...out, height: Math.round(out.height + excess) };
  }
  return out;
}

/**
 * Which cards of a group take the whole row of a grid of two columns: the wide ones, and one
 * which would be alone in its row beside an empty cell.
 *
 * @param {boolean[]} wide whether each card is wide (`spansRow`)
 * @returns {boolean[]} whether each card spans the row
 */
export function cardSpans(wide) {
  const spans = [...wide];
  let column = 0;
  for (let k = 0; k < wide.length; k += 1) {
    if (wide[k]) {
      column = 0;
      continue;
    }
    if (column === 0 && (k + 1 === wide.length || wide[k + 1])) {
      spans[k] = true;
      continue;
    }
    column = (column + 1) % 2;
  }
  return spans;
}

/** The colours of a dark page (`style.css`): its text (ink), its muted text (ink-muted), the
 * paper of a card (surface), a red and a grey which read on it. */
export const DARK = { text: "#eceef0", muted: "#aab2b9", paper: "#1b1e21", red: "#ef6f6c", grey: "#4a5157" };

/** The colours of the plots of the fit report which do not read on a dark page, and theirs. */
const DARKENED = { "#000000": DARK.text, "#1b1f24": DARK.text, "#1d2024": DARK.text, "#696969": DARK.muted, "#8b0000": DARK.red, "#c8c8c8": DARK.grey, "#ffffff": DARK.paper };

/** The least contrast of a mark of a plot on the paper of a dark card, the one of WCAG for
 * graphics: the darkest colours of a palette (the dark purples and blues where `turbo` and
 * `viridis` begin) are drawn lighter on a dark page, in their hue. */
const LEAST_CONTRAST = 3;

/** The relative luminance of WCAG of the channels `[r, g, b]` in 0 to 1. */
function luminance(rgb) {
  const [r, g, b] = rgb.map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

const PAPER = luminance(DARK.paper.match(/[0-9a-f]{2}/g).map((c) => parseInt(c, 16) / 255));

/** The channels of a lightness `l`, a saturation `s` and a hue `h` of HSL, all in 0 to 1. */
function fromHsl(h, s, l) {
  const k = (n) => (n + h * 12) % 12;
  const a = s * Math.min(l, 1 - l);
  return [0, 8, 4].map((n) => l - a * Math.max(-1, Math.min(k(n) - 3, 9 - k(n), 1)));
}

/** A colour `#rrggbb` as light as it must be to read on the paper of a dark card, in its hue and
 * saturation; any other colour as it is. */
function readable(colour) {
  if (!/^#[0-9a-f]{6}$/.test(colour)) return colour;
  const rgb = colour.match(/[0-9a-f]{2}/g).map((c) => parseInt(c, 16) / 255);
  if ((luminance(rgb) + 0.05) / (PAPER + 0.05) >= LEAST_CONTRAST) return colour;
  const high = Math.max(...rgb);
  const low = Math.min(...rgb);
  let l = (high + low) / 2;
  const s = high === low ? 0 : (high - low) / (1 - Math.abs(2 * l - 1));
  let h = 0;
  if (high !== low) {
    const d = high - low;
    if (high === rgb[0]) h = ((rgb[1] - rgb[2]) / d + 6) % 6;
    else if (high === rgb[1]) h = (rgb[2] - rgb[0]) / d + 2;
    else h = (rgb[0] - rgb[1]) / d + 4;
    h /= 6;
  }
  let lifted = rgb;
  while (l < 1 && (luminance(lifted) + 0.05) / (PAPER + 0.05) < LEAST_CONTRAST) {
    l = Math.min(1, l + 0.01);
    lifted = fromHsl(h, s, l);
  }
  return `#${lifted.map((c) => Math.round(255 * c).toString(16).padStart(2, "0")).join("")}`;
}

/** The fields of an element and of its style which hold a colour (docs/plot.md). */
const COLOURS = new Set(["color", "fill", "edge", "edge_color", "error_color", "stroke", "median_color", "missing", "fill_alt", "background"]);

/**
 * An element and its style with their colours in the ones of a dark page; nothing else changes.
 * A white text is one over a bar (the share of a cost), which stays white on its colour.
 */
function recolour(value, text = false) {
  if (Array.isArray(value)) return value.map((item) => recolour(item, text));
  if (!value || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, item]) => {
      if (typeof item !== "string") return [key, recolour(item, text)];
      if (!COLOURS.has(key)) return [key, item];
      const colour = item.toLowerCase();
      // the edge of a marker or a bar is the paper around it, as white is on a light page; the
      // edge of a hollow marker is the mark itself
      if (colour === "#000000" && (key === "edge" || key === "edge_color")) return [key, value.fill === "none" ? DARK.text : DARK.paper];
      if (text && colour === "#ffffff") return [key, item];
      return [key, DARKENED[colour] ?? readable(colour)];
    }),
  );
}

/**
 * The spec of a figure in the colours of the theme of the page: the plots of the report draw in
 * black, dark grey and dark red, and fill white, which a dark page takes its own colours for, and
 * the darkest colours of their palettes, which a dark page draws lighter (`readable`).
 * The page restyles the axes, the titles and the legends of a figure (`style.css`); the colours
 * of its elements are the spec's, which a marker drawn by `<use>` takes from no stylesheet.
 *
 * @param {object} spec the spec, which stays as it is
 * @param {string} theme `light` or `dark`
 * @returns {object} the spec, the same one for the light theme
 */
export function themed(spec, theme) {
  if (theme !== "dark") return spec;
  return { ...spec, plots: spec.plots.map((plot) => ({ ...plot, elements: (plot.elements ?? []).map((element) => recolour(element, element.kind === "text")) })) };
}
