// The layout of a plot of the report in its card or in the full window: the panels of a grid of
// panels flow into the columns which fit, the axis labels on the outer panels, a legend at the
// right moves below a narrow figure, and the figure is as wide as its box with its legends.

import path from "node:path";
import { readFileSync } from "node:fs";
import { beforeAll, describe, expect, it } from "vitest";

import { loadPlot } from "../../../js/plot.mjs";
import { DARK, cardSpans, layoutSpec, sizeFigure, spansRow, themed } from "../src/core/layout.js";
import { runtimeDir } from "./helpers.js";

/** A grid of `n` panels as sbmlsim-fitplots lays them out: three columns of 330 by 330 pixels. */
function panels(n, { legend = true } = {}) {
  const columns = Math.min(3, n);
  const rows = Math.ceil(n / columns);
  return {
    contract: "figure/1",
    width: 330 * columns,
    height: rows === 1 ? 360 : 690,
    title: "Goodness of fit",
    grid: { rows, columns, wspace: 0.3, hspace: 0.3 },
    ...(legend ? { legends: [{ groups: ["a"], position: "right", title: "experiment", frame: false }] } : {}),
    plots: Array.from({ length: n }, (_, k) => ({
      id: `panel_${k}`,
      row: Math.floor(k / columns),
      column: k % columns,
      row_span: 1,
      column_span: 1,
      title: `observable ${k}`,
      x: { label: "Measurement y", scale: "linear", label_visible: k + columns >= n },
      y: { label: "Prediction f(x)", scale: "linear", label_visible: k % columns === 0 },
      elements: [{ id: `points_${k}`, kind: "curve", x: [1, 2], y: [1, 2], label: "a", legend: "a" }],
    })),
  };
}

const single = {
  contract: "figure/1",
  width: 400,
  height: 400,
  title: "Waterfall",
  grid: { rows: 1, columns: 1 },
  plots: [{ id: "waterfall", row: 0, column: 0, x: { label: "start" }, y: { label: "objective" }, elements: [] }],
};

const place = (spec) => spec.plots.map(({ row, column }) => [row, column]);
const labels = (spec) => spec.plots.map(({ x, y }) => [x.label_visible, y.label_visible]);

describe("layoutSpec", () => {
  it("draws a single plot at the width of its box and its own height, without its title in a card", () => {
    const spec = layoutSpec(single, { width: 520 });
    expect(spec).toMatchObject({ width: 520, height: 400 });
    expect(spec).not.toHaveProperty("title");
    expect(layoutSpec(single, { width: 520, titled: true }).title).toBe("Waterfall");
    // the spec of the builder stays as it was
    expect(single.width).toBe(400);
  });

  it("lays a figure out at no less than 70 % of its width, which a narrower box scales down", () => {
    expect(layoutSpec(single, { width: 200 }).width).toBe(280);
    expect(layoutSpec({ ...single, width: 680 }, { width: 343 }).width).toBe(476);
    expect(layoutSpec(single, { width: 300 }).width).toBe(300);
  });

  it("flows the panels of a grid into the columns which fit, the labels on the outer panels", () => {
    const wide = layoutSpec(panels(4), { width: 1300 });
    expect(wide.grid).toMatchObject({ rows: 1, columns: 4 });
    expect(wide.height).toBe(345);
    expect(labels(wide)).toEqual([[true, true], [true, false], [true, false], [true, false]]);

    const two = layoutSpec(panels(4), { width: 700 });
    expect(two.grid).toMatchObject({ rows: 2, columns: 2 });
    expect(place(two)).toEqual([[0, 0], [0, 1], [1, 0], [1, 1]]);
    expect(two.height).toBe(690);
    expect(labels(two)).toEqual([[false, true], [false, false], [true, true], [true, false]]);

    const three = layoutSpec(panels(3), { width: 400 });
    expect(three.grid).toMatchObject({ rows: 3, columns: 1 });
    expect(three.height).toBe(1080);
    expect(labels(three)).toEqual([[false, true], [false, true], [true, true]]);
  });

  it("shows the ticks of an axis the panels share on the outer panels where they flow", () => {
    // the panels of the sensitivity in a row: the parameters on the first one only
    const row = panels(3);
    row.plots.forEach((plot) => (plot.y.ticks_visible = plot.column === 0));
    const flowed = layoutSpec(row, { width: 700 });
    expect(flowed.plots.map(({ y }) => y.ticks_visible)).toEqual([true, false, true]);
    // ticks the builder shows on every panel stay on every panel
    const own = layoutSpec(panels(3), { width: 700 });
    expect(own.plots.map(({ y }) => y.ticks_visible)).toEqual([undefined, undefined, undefined]);
  });

  it("moves a legend at the right below a narrow figure", () => {
    expect(layoutSpec(panels(2), { width: 900 }).legends[0].position).toBe("right");
    expect(layoutSpec(panels(2), { width: 420 }).legends[0].position).toBe("bottom");
  });

  it("fills the full window with the panels as near to their shape as the window allows", () => {
    const spec = layoutSpec(panels(4), { width: 1800, height: 900, expanded: true });
    // the head of the window shows the title; a row of four panels is not taller than their shape
    expect(spec).toMatchObject({ width: 1800, height: Math.round((450 / (330 / 345)) * 1.25) });
    expect(spec).not.toHaveProperty("title");
    expect(spec.grid).toMatchObject({ rows: 1, columns: 4 });
    const tall = layoutSpec(panels(4), { width: 900, height: 900, expanded: true });
    expect(tall.grid).toMatchObject({ rows: 2, columns: 2 });
    expect(layoutSpec(single, { width: 1200, height: 800, expanded: true })).toMatchObject({ width: 1200, height: 800 });
    // a little larger panels do not make up for an empty cell
    expect(layoutSpec(panels(3), { width: 1200, height: 900, expanded: true }).grid).toMatchObject({ rows: 1, columns: 3 });
  });

  it("draws no panel of the full window much taller than the builder's", () => {
    // three panels of 330 by 360 in a row of 1800 by 1000: 600 wide, at most 1.25 times as tall as their shape
    const spec = layoutSpec(panels(3), { width: 1800, height: 1000, expanded: true });
    expect(spec.grid).toMatchObject({ rows: 1, columns: 3 });
    expect(spec.height).toBe(Math.round((600 / (330 / 360)) * 1.25));
    expect(layoutSpec(single, { width: 400, height: 1000, expanded: true }).height).toBe(500);
  });

  it("keeps the layout of plots which span columns", () => {
    const spanning = {
      ...panels(2, { legend: false }),
      grid: { rows: 1, columns: 3 },
      plots: panels(2).plots.map((p, k) => ({ ...p, column: k === 0 ? 0 : 2, column_span: k === 0 ? 2 : 1 })),
    };
    const spec = layoutSpec(spanning, { width: 400 });
    expect(spec.grid).toEqual(spanning.grid);
    expect(place(spec)).toEqual(place(spanning));
  });
});

describe("spansRow", () => {
  it("gives a card of the whole row to a grid of panels and to a wide figure", () => {
    expect(spansRow(panels(3))).toBe(true);
    expect(spansRow(panels(1))).toBe(false);
    expect(spansRow(single)).toBe(false);
    expect(spansRow({ ...single, width: 800 })).toBe(false);
    expect(spansRow({ ...single, width: 1000 })).toBe(true);
  });
});

describe("themed", () => {
  const spec = {
    ...single,
    plots: [
      {
        ...single.plots[0],
        elements: [
          { id: "identity", kind: "curve", style: { color: "#000000", line: { type: "solid" } } },
          { id: "data", kind: "curve", style: { color: "#000000", marker: { type: "square", fill: "#000000", edge: "#000000" } } },
          { id: "twofold", kind: "curve", style: { color: "#8B0000" } },
          { id: "points", kind: "curve", style: { color: "#1f77b4", marker: { edge: "#000000", fill: "#ffffff" } } },
          { id: "note", kind: "text", text: "#000000 is no colour here", style: { color: "#696969" } },
          { id: "bounds", kind: "bar", style: { color: "#c8c8c8" } },
          { id: "names", kind: "bar", categories: ["#000000", "b"], labels: ["#ffffff"], style: { color: "#000000" } },
        ],
      },
    ],
  };

  it("keeps a spec of the light theme as it is", () => {
    expect(themed(spec, "light")).toBe(spec);
  });

  it("draws black, dark grey and dark red in the colours of a dark page, the edges of markers in its paper", () => {
    const [identity, data, twofold, points, note, bounds, names] = themed(spec, "dark").plots[0].elements;
    expect(identity.style.color).toBe(DARK.text);
    expect(data.style.marker).toEqual({ type: "square", fill: DARK.text, edge: DARK.paper });
    expect(twofold.style.color).toBe(DARK.red);
    expect(points.style).toEqual({ color: "#1f77b4", marker: { edge: DARK.paper, fill: DARK.paper } });
    expect(note).toMatchObject({ text: "#000000 is no colour here", style: { color: DARK.muted } });
    expect(bounds.style.color).toBe(DARK.grey);
    // only the fields of colours change, never a category or a label which reads like one
    expect(names).toMatchObject({ categories: ["#000000", "b"], labels: ["#ffffff"], style: { color: DARK.text } });
    // the spec of the builder stays as it was
    expect(spec.plots[0].elements[0].style.color).toBe("#000000");
  });

  it("draws the edge of a hollow marker, which is the mark, in the colour of the text", () => {
    const nominal = { id: "nominal", kind: "curve", style: { color: "#000000", marker: { type: "diamond", fill: "none", edge: "#000000" } } };
    const dark = themed({ ...spec, plots: [{ ...spec.plots[0], elements: [nominal] }] }, "dark");
    expect(dark.plots[0].elements[0].style.marker).toEqual({ type: "diamond", fill: "none", edge: DARK.text });
  });

  it("draws the black error bars of bars in the colour of the text", () => {
    const indices = { id: "S1_0", kind: "bar", x: [0], height: [0.5], err: [0.1], error_color: "#000000", style: { color: "#2a78d6" } };
    const dark = themed({ ...spec, plots: [{ ...spec.plots[0], elements: [indices] }] }, "dark");
    expect(dark.plots[0].elements[0]).toMatchObject({ error_color: DARK.text, style: { color: "#2a78d6" } });
  });

  it("draws the darkest colours of a palette lighter, in their hue, so they read on the dark paper", () => {
    // the first colours of turbo and viridis; the blue of matplotlib reads as it is
    const curves = ["#30123b", "#440154", "#1f77b4"].map((color, k) => ({ id: `c${k}`, kind: "curve", style: { color } }));
    const dark = themed({ ...spec, plots: [{ ...spec.plots[0], elements: curves }] }, "dark");
    const [turbo, viridis, blue] = dark.plots[0].elements.map((element) => element.style.color);
    const channels = (colour) => colour.match(/[0-9a-f]{2}/g).map((c) => parseInt(c, 16) / 255);
    const luminance = (colour) =>
      channels(colour)
        .map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4))
        .reduce((sum, c, k) => sum + [0.2126, 0.7152, 0.0722][k] * c, 0);
    const contrast = (colour) => (luminance(colour) + 0.05) / (luminance(DARK.paper) + 0.05);
    for (const colour of [turbo, viridis]) {
      expect(contrast(colour)).toBeGreaterThanOrEqual(3);
      expect(contrast(colour)).toBeLessThan(3.2);
    }
    // purple stays purple: blue over green, red over green
    for (const colour of [turbo, viridis]) {
      const [r, g, b] = channels(colour);
      expect(b).toBeGreaterThan(g);
      expect(r).toBeGreaterThan(g);
    }
    expect(blue).toBe("#1f77b4");
  });

  it("keeps a white text over a bar white, which reads on the colour of the bar", () => {
    const share = { id: "share_0", kind: "text", text: "16 (33%)", style: { color: "#ffffff" } };
    const dark = themed({ ...spec, plots: [{ ...spec.plots[0], elements: [share] }] }, "dark");
    expect(dark.plots[0].elements[0].style.color).toBe("#ffffff");
  });
});

describe("cardSpans", () => {
  it("gives the whole row to a wide card and to a card which would be alone in its row of two", () => {
    expect(cardSpans([false, false])).toEqual([false, false]);
    expect(cardSpans([false, true])).toEqual([true, true]);
    expect(cardSpans([true, false, false, false])).toEqual([true, false, false, true]);
    expect(cardSpans([true, true, false, false])).toEqual([true, true, false, false]);
    expect(cardSpans([false, true, false, false, true])).toEqual([true, true, false, false, true]);
    expect(cardSpans([])).toEqual([]);
  });
});

const runtime = runtimeDir();

describe.skipIf(runtime === null)("sizeFigure through plot.wasm", () => {
  let plot;
  beforeAll(async () => {
    plot = await loadPlot(readFileSync(path.join(runtime, "plot.wasm")));
  });

  it("gives a spec whose figure with its legend is as wide as the box", () => {
    const spec = panels(3);
    spec.plots.forEach((p) => (p.elements[0].label = "a long name of an experiment"));
    for (const width of [1100, 760, 380]) {
      const sized = sizeFigure(spec, { width }, plot);
      const { width: drawn } = plot.geometry(sized);
      expect(drawn).toBeLessThanOrEqual(width + 0.5);
      expect(drawn).toBeGreaterThan(width - 40);
    }
  });

  it("gives a plot of equal axes a square panel in a card and in the full window", () => {
    const names = ["log10_Epo_degradation_BaF3", "log10_k_exp_hetero", "log10_k_phos"];
    const spec = plot.fitPlot("correlation", { parameters: names, matrix: names.map((_, i) => names.map((_, j) => (i === j ? 1 : 0.2))) });
    for (const box of [{ width: 1300 }, { width: 640 }, { width: 350 }, { width: 1400, height: 600, expanded: true }, { width: 500, height: 900, expanded: true }]) {
      const sized = sizeFigure(spec, box, plot);
      const { rect } = plot.geometry(sized).plots[0];
      expect(Math.abs(rect.width - rect.height), JSON.stringify(box)).toBeLessThan(1);
      expect(sized.height).toBeLessThanOrEqual(box.expanded ? box.height : spec.height);
      expect(sized.width).toBeLessThanOrEqual(box.width);
    }
  });

  it("builds a figure again for the width it is drawn at, no less than its share of the builder's", () => {
    const rows = ["Mandema1992__fm_mid1oh_iv", "Smith1981__fm_mid_po_tab", "a"].map((observableId) => ({ observableId, time: 0, measurement: 1 }));
    const input = { measurements: rows, simulated: [1.1, 1.5, 3] };
    const spec = plot.fitPlot("cost_bar", input);
    const asked = [];
    const build = (width) => {
      asked.push(width);
      return plot.fitPlot("cost_bar", { ...input, width });
    };
    for (const box of [{ width: 330 }, { width: 900 }, { width: 500, height: 900, expanded: true }]) {
      asked.length = 0;
      const sized = sizeFigure(spec, box, plot, build);
      const width = box.expanded ? box.width : Math.max(box.width, Math.round(0.7 * spec.width));
      expect(asked).toEqual([width]);
      expect(sized.width).toBe(width);
      expect(plot.geometry(sized).width).toBeCloseTo(width, 1);
    }
  });

  it("gives a spec whose figure with its legend fills the full window and no more", () => {
    const spec = panels(4);
    spec.legends[0].position = "bottom";
    const sized = sizeFigure(spec, { width: 1200, height: 700, expanded: true }, plot);
    const drawn = plot.geometry(sized);
    expect(drawn.height).toBeLessThanOrEqual(700.5);
    expect(drawn.height).toBeGreaterThan(660);
  });
});
