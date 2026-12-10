// @vitest-environment jsdom
// The fit report of the results view as a reader sees it: the plots in their groups, a note in
// place of a plot with nothing to show, a grid of panels in a card of the whole row, a plot
// expanded to the full window and downloaded as SVG.

import path from "node:path";
import { readFileSync } from "node:fs";
import { createApp, h, markRaw, nextTick, reactive } from "vue";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

import { createFitPlots, loadPlot } from "../../../js/plot.mjs";
import { exampleTables, runtimeDir } from "./helpers.js";

const runtime = runtimeDir();
const renderer = { plot: null };

vi.mock("../src/runtime.js", () => ({
  loadHost: async () => ({ createFitPlots }),
  loadRenderer: async () => renderer.plot,
  runtimeUrl: (name = "") => `runtime/${name}`,
}));

// jsdom lays nothing out: a figure is never drawn, its card is
globalThis.ResizeObserver = class {
  observe() {}
  disconnect() {}
};
window.HTMLDialogElement.prototype.showModal = function showModal() {
  this.open = true;
};
window.HTMLDialogElement.prototype.close = function close() {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const { default: ResultsView } = await import("../src/components/ResultsView.vue");

const tables = exampleTables("Perelson_Science1996");
const rows = tables.measurements.rows;
const summary = {
  parameters: [
    { id: "c", nominal: 3, lower: 0.01, upper: 100 },
    { id: "delta", nominal: 0.5, lower: 0.001, upper: 10 },
  ],
  tables,
};

function run(index, objective, status = "RelativeCostTolerance") {
  const failed = status === "Failed";
  return {
    index,
    x: [2.5, 0.4],
    objective,
    cost: objective + 3,
    offset: 3,
    iterations: failed ? 0 : 2,
    simulations: 10,
    status,
    converged: status === "RelativeCostTolerance",
    trace: failed ? [] : [objective + 12, objective + 4, objective + 3],
    error: failed ? "the engine broke" : null,
  };
}

const evaluation = {
  llh: -12,
  chi2: 3,
  simulated: rows.map(({ measurement }, k) => Number(measurement) * (1 + 0.2 * Math.sin(k + 1))),
  sigma: rows.map(() => 1),
  logLikelihoods: rows.map(() => -1),
  failures: [],
};

function resultOf(runs, extra = {}) {
  return { best: runs[0], runs, stopped: false, seconds: 1, evaluation, evaluationError: null, ...extra };
}

const mounted = [];

async function mount(result) {
  const state = reactive({ problem: { title: "Perelson 1996", summary: markRaw(summary), example: null }, settings: {}, result: markRaw(result) });
  const element = document.createElement("div");
  document.body.append(element);
  const app = createApp({ provide: { store: { state } }, render: () => h(ResultsView) });
  app.mount(element);
  mounted.push(app);
  // the renderer loads, the figures are built
  for (let k = 0; k < 5; k += 1) await nextTick();
  await new Promise((resolve) => setTimeout(resolve, 0));
  await nextTick();
  return element;
}

const card = (element, key) => element.querySelector(`.plot[data-plot="${key}"]`);

describe.skipIf(runtime === null)("the fit report of the results view", () => {
  beforeAll(async () => {
    renderer.plot = await loadPlot(readFileSync(path.join(runtime, "plot.wasm")));
  });

  afterEach(() => {
    while (mounted.length > 0) mounted.pop().unmount();
    document.body.innerHTML = "";
  });

  it("shows the plots under Optimization, Fit quality and Parameters and observables", async () => {
    const element = await mount(resultOf([run(0, 12), run(1, 14)]));
    const groups = [...element.querySelectorAll(".report-group")];
    expect(groups.map((group) => group.querySelector("h2").textContent)).toEqual([
      "Optimization",
      "Fit quality",
      "Parameters and observables",
    ]);
    expect(groups.map((group) => [...group.querySelectorAll(".plot h3")].map((h3) => h3.textContent))).toEqual([
      ["Waterfall", "Optimizer traces"],
      ["Goodness of fit", "Bland-Altman", "Residuals", "Cost per observable"],
      ["Parameters", "Observables"],
    ]);
    for (const plot of element.querySelectorAll(".plot")) {
      expect(plot.querySelector(".figure-frame")).not.toBeNull();
      const title = plot.querySelector("h3").textContent;
      expect([...plot.querySelectorAll(".tools button")].map((button) => button.getAttribute("aria-label"))).toEqual([
        `Download ${title} as SVG`,
        `Download ${title} as PNG`,
        `Expand ${title}`,
      ]);
    }
    // the single plots of a problem of one observable share their rows in pairs
    for (const plot of element.querySelectorAll(".plot")) expect(plot.classList.contains("wide")).toBe(false);
  });

  it("notes the plots of a best point which could not be evaluated, and draws the others", async () => {
    const element = await mount(resultOf([run(0, 12)], { evaluation: null, evaluationError: "the evaluation broke" }));
    for (const key of ["goodness", "bland-altman", "residuals", "cost", "observables"]) {
      expect(card(element, key).querySelector(".figure-frame")).toBeNull();
      expect(card(element, key).querySelector(".empty").textContent).toContain("The best point could not be evaluated: the evaluation broke");
      expect(card(element, key).querySelector(".tools")).toBeNull();
    }
    for (const key of ["waterfall", "traces", "parameters"]) expect(card(element, key).querySelector(".figure-frame")).not.toBeNull();
  });

  it("notes every plot of a best fit when every start failed", async () => {
    const element = await mount(resultOf([run(0, Infinity, "Failed"), run(1, Infinity, "Failed")], { evaluation: null }));
    expect(card(element, "waterfall").querySelector(".figure-frame")).not.toBeNull();
    expect(card(element, "parameters").querySelector(".empty").textContent).toContain("Every start failed: there is no best fit.");
  });

  it("expands a plot to the full window, which closes again", async () => {
    const element = await mount(resultOf([run(0, 12), run(1, 14)]));
    card(element, "goodness").querySelector("button[aria-label='Expand Goodness of fit']").click();
    await nextTick();
    await nextTick();
    const dialog = element.querySelector("dialog.expanded-plot");
    expect(dialog.open).toBe(true);
    expect(dialog.querySelector("h2").textContent).toBe("Goodness of fit");
    expect(dialog.querySelector(".figure-frame.expanded")).not.toBeNull();
    dialog.querySelector("button[aria-label=Close]").click();
    await nextTick();
    expect(dialog.open).toBe(false);
    expect(dialog.querySelector("h2")).toBeNull();
  });

  /** Catches the downloads of the page: their blobs and their names. */
  function downloads() {
    const caught = { blobs: [], names: [] };
    const spies = [
      vi.spyOn(URL, "createObjectURL").mockImplementation((blob) => {
        caught.blobs.push(blob);
        return "blob:figure";
      }),
      vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {}),
      vi.spyOn(window.HTMLAnchorElement.prototype, "click").mockImplementation(function download() {
        caught.names.push(this.download);
      }),
    ];
    return { caught, restore: () => spies.forEach((spy) => spy.mockRestore()) };
  }

  it("downloads a plot as the SVG of its builder, with its title", async () => {
    const element = await mount(resultOf([run(0, 12), run(1, 14)]));
    const { caught, restore } = downloads();
    try {
      card(element, "waterfall").querySelector("button[aria-label='Download Waterfall as SVG']").click();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(caught.names).toEqual(["Perelson_1996-waterfall.svg"]);
      expect(caught.blobs[0].type).toBe("image/svg+xml");
      const svg = await caught.blobs[0].text();
      expect(svg).toMatch(/^<svg/);
      expect(svg).toContain("Waterfall");
    } finally {
      restore();
    }
  });

  it("says why a plot could not be downloaded", async () => {
    const element = await mount(resultOf([run(0, 12), run(1, 14)]));
    const { caught, restore } = downloads();
    const render = vi.spyOn(renderer.plot, "render").mockImplementation(() => {
      throw new Error("the renderer broke");
    });
    try {
      card(element, "waterfall").querySelector("button[aria-label='Download Waterfall as SVG']").click();
      for (let k = 0; k < 20 && !element.querySelector("[role=alert]"); k += 1) await new Promise((resolve) => setTimeout(resolve, 10));
      expect(caught.names).toEqual([]);
      expect(element.querySelector("[role=alert] .alert-title").textContent).toBe("Waterfall could not be downloaded as SVG");
      expect(element.querySelector("[role=alert] .alert-message").textContent).toBe("the renderer broke");
    } finally {
      render.mockRestore();
      restore();
    }
  });
});
