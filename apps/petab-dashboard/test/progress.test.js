// The live figure of a fit: the objective of every iteration of every start, as a `figure/1` spec
// which plot.wasm draws.

import path from "node:path";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { loadPlot } from "../../../js/plot.mjs";
import { progressSpec } from "../src/core/progress.js";
import { runtimeDir } from "./helpers.js";

const curves = (spec) => spec.plots[0].elements;

describe("progressSpec", () => {
  it("draws a curve of objective against iteration per start, the best one stressed", () => {
    const spec = progressSpec([[10, 4, 2], [8, 6, 5, 4.5]], { best: 0 });
    expect(spec.contract).toBe("figure/1");
    expect(curves(spec).map(({ x, y }) => [x, y])).toEqual([
      [[0, 1, 2], [10, 4, 2]],
      [[0, 1, 2, 3], [8, 6, 5, 4.5]],
    ]);
    expect(spec.plots[0].y.scale).toBe("log");
    expect(spec.plots[0].y.label).toBe("objective");
    expect(curves(spec)[0].style.line.width).toBeGreaterThan(curves(spec)[1].style.line.width);
    expect(curves(spec).map(({ label }) => label)).toEqual(["start 1", "start 2"]);
  });

  it("leaves out what is not reported yet and what is no number", () => {
    const spec = progressSpec([[], [5, null, 3, Number.NaN, Infinity, 2], [Number.NaN]]);
    expect(curves(spec)).toHaveLength(1);
    expect(curves(spec)[0]).toMatchObject({ label: "start 2", x: [0, 2, 5], y: [5, 3, 2] });
    expect(progressSpec([[], []])).toBeNull();
    expect(progressSpec([])).toBeNull();
  });

  it("has ticks of whole iterations", () => {
    expect(progressSpec([[3, 2, 1]]).plots[0].x).toMatchObject({ min: 0, max: 2, ticks: [0, 1, 2] });
    expect(progressSpec([[3]]).plots[0].x).toMatchObject({ min: 0, max: 1, ticks: [0, 1] });
    const long = progressSpec([Array.from({ length: 101 }, (_, k) => 200 - k)]).plots[0].x;
    expect(long.ticks).toEqual([0, 20, 40, 60, 80, 100]);
    expect(long.ticks.every(Number.isInteger)).toBe(true);
  });

  it("shows every decade of the costs on its log axis, the start of 1e14 and the optimum of 1e2", () => {
    const y = progressSpec([[3e14, 1e9, 138.2]]).plots[0].y;
    expect(y.max_decades).toBeGreaterThanOrEqual(Math.log10(3e14 / 138.2));
    expect(progressSpec([[5, 5]]).plots[0].y.max_decades).toBeGreaterThanOrEqual(1);
  });

  it("is the spec of its golden file (UPDATE_GOLDEN=1 writes it)", () => {
    const golden = path.join(import.meta.dirname, "golden", "progress.json");
    const spec = progressSpec([[3e14, 2e9, 4e4, 150.5, 138.2], [7e6, Number.NaN, 900, 147.6], []], { best: 0 });
    const text = `${JSON.stringify(spec, null, 2)}\n`;
    if (process.env.UPDATE_GOLDEN) writeFileSync(golden, text);
    expect(existsSync(golden)).toBe(true);
    expect(text).toBe(readFileSync(golden, "utf8"));
  });

  it("draws an objective which is not positive on a linear axis", () => {
    expect(progressSpec([[1, 0]]).plots[0].y.scale).toBe("linear");
  });

  it("hides the legend of many starts and is the same spec for the same traces", () => {
    const many = Array.from({ length: 12 }, (_, k) => [k + 2, k + 1]);
    expect(progressSpec(many).plots[0].legend).toBe(false);
    expect(JSON.stringify(progressSpec(many))).toBe(JSON.stringify(progressSpec(many)));
  });

  const runtime = runtimeDir();
  it.skipIf(runtime === null)("is drawn by plot.wasm, also of one start and with values which are no numbers", async () => {
    const plot = await loadPlot(readFileSync(path.join(runtime, "plot.wasm")));
    for (const traces of [[[10, 4, 2], [8, 6]], [[3]], [[5, Number.NaN, 2], [Infinity]], Array.from({ length: 12 }, () => [3, 2, 1])]) {
      const svg = plot.render(progressSpec(traces, { best: 0 }));
      expect(svg).toMatch(/^<svg/);
    }
  });
});
