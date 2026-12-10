// The figures of a fit in a JavaScript host: `plot.wasm` builds the golden spec of every input of
// `sbmlsim-fitplots` (`crates/fitplots/tests/inputs`), the spec the python package builds, and
// the spec renders.

import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import test from "node:test";

import { FIT_PLOTS, PlotError, createFitPlots, loadPlot } from "../plot.mjs";
import { ROOT, runtimeDir } from "./helpers.mjs";

const FITPLOTS = path.join(ROOT, "crates", "fitplots", "tests");
const wasm = () => path.join(runtimeDir(), "plot.wasm");
const read = (file) => JSON.parse(readFileSync(file, "utf8"));

/** The cases of the crate: the plot, the name of the case and the input. */
function cases() {
  return readdirSync(path.join(FITPLOTS, "inputs"))
    .filter((name) => name.endsWith(".json"))
    .sort()
    .map((name) => {
      const stem = name.slice(0, -".json".length);
      const [plot] = stem.split("__");
      return { plot, stem, input: read(path.join(FITPLOTS, "inputs", name)) };
    });
}

test("every input gives the golden spec of sbmlsim-fitplots, which renders", async () => {
  const plot = await loadPlot(wasm());
  const fitPlots = createFitPlots({ plot });
  const all = cases();
  assert.ok(all.length > 10, `${all.length} cases`);
  for (const { plot: name, stem, input } of all) {
    const golden = read(path.join(FITPLOTS, "golden", `${stem}.json`));
    assert.deepEqual(plot.fitPlot(name, input), golden, stem);
    const method = FIT_PLOTS[name];
    assert.equal(typeof fitPlots[method], "function", `${name} as ${method}`);
    const spec = fitPlots[method](input);
    assert.deepEqual(spec, golden, `${stem} by ${method}`);
    assert.ok(plot.render(spec).startsWith("<svg"), stem);
  }
});

test("every plot of the crate has a function", async () => {
  const plot = await loadPlot(wasm());
  const fitPlots = createFitPlots({ plot });
  const plots = new Set(cases().map((c) => c.plot));
  assert.deepEqual(new Set(Object.keys(FIT_PLOTS)), plots);
  assert.deepEqual(new Set(Object.keys(fitPlots)), new Set(Object.values(FIT_PLOTS)));
});

test("typed arrays and values which are not finite are the input of a fit", async () => {
  const plot = await loadPlot(wasm());
  const { waterfall, goodnessOfFit } = createFitPlots({ plot });
  // a failed start: the objective of a run which is not finite is the same as none
  const runs = [
    { objective: 3.5, status: "SolverConverged" },
    { objective: Infinity, status: "Failed" },
    { objective: NaN },
    { objective: 4.0, status: "MaxIterations" },
  ];
  const plain = [
    { objective: 3.5, status: "SolverConverged" },
    { objective: "Infinity", status: "Failed" },
    { objective: null },
    { objective: 4.0, status: "MaxIterations" },
  ];
  assert.deepEqual(waterfall({ runs }), waterfall({ runs: plain }));
  const measurements = [
    { observableId: "a", time: 0, measurement: 1 },
    { observableId: "a", time: 1, measurement: 2 },
    { observableId: "a", time: 2, measurement: 4 },
  ];
  assert.deepEqual(
    goodnessOfFit({ measurements, simulated: new Float64Array([1.1, NaN, 3.9]) }),
    goodnessOfFit({ measurements, simulated: [1.1, null, 3.9] }),
  );
});

test("the noise of an observable from the observable table is the noise of its measurements", async () => {
  const plot = await loadPlot(wasm());
  const { residualBoxplot, costBar } = createFitPlots({ plot });
  const measurements = [
    { observableId: "a", time: 0, measurement: 10 },
    { observableId: "a", time: 1, measurement: 20 },
    { observableId: "b", time: 0, measurement: 3 },
  ];
  const simulated = new Float64Array([12, 18, 2.5]);
  const sigma = [0.1, 0.1, 1];
  // the rows of observables.tsv, an empty cell a normal noise
  const observables = [
    { observableId: "a", noiseDistribution: "log-normal" },
    { observableId: "b", noiseDistribution: "" },
  ];
  const rows = measurements.map((row, k) => ({ ...row, noiseDistribution: k < 2 ? "log-normal" : "normal" }));
  for (const build of [residualBoxplot, costBar]) {
    assert.deepEqual(build({ measurements, simulated, sigma, observables }), build({ measurements: rows, simulated, sigma }));
  }
  const spec = residualBoxplot({ measurements, simulated, sigma, observables });
  const points = spec.plots[0].elements.find(({ id }) => id === "points_0");
  assert.ok(Math.abs(points.y[0] - Math.log(10 / 12) / 0.1) < 1e-12);
  assert.throws(
    () => costBar({ measurements, simulated, observables: [{ observableId: "a", noiseDistribution: "lognormal" }] }),
    (e) => e instanceof PlotError && /lognormal/.test(e.message),
  );
});

test("a request which is wrong is refused with what is wrong", async () => {
  const plot = await loadPlot(wasm());
  const { waterfall, goodnessOfFit } = createFitPlots({ plot });
  assert.throws(() => plot.fitPlot("pie", {}), (e) => e instanceof PlotError && /pie/.test(e.message));
  assert.throws(() => waterfall({ runs: 3 }), (e) => e instanceof PlotError && /runs/.test(e.message));
  assert.throws(
    () => goodnessOfFit({ measurements: [{ observableId: "a", measurement: 1 }], simulated: [] }),
    (e) => e instanceof PlotError && /1 measurements and 0 simulated values/.test(e.message),
  );
  assert.throws(() => createFitPlots({}), TypeError);
  // a refused request leaves the instance usable
  assert.ok(plot.render(waterfall({ runs: [{ objective: 1 }] })).startsWith("<svg"));
});

test("a spec with an infinite value still draws it as a gap", async () => {
  const plot = await loadPlot(wasm());
  const spec = {
    contract: "figure/1",
    width: 300,
    height: 200,
    grid: { rows: 1, columns: 1 },
    plots: [
      {
        id: "p",
        row: 0,
        column: 0,
        x: { label: "t" },
        y: { label: "c" },
        elements: [{ id: "c", kind: "curve", x: [0, 1, 2], y: [1, Infinity, 4] }],
      },
    ],
  };
  assert.ok(plot.render(spec).startsWith("<svg"));
  assert.equal(plot.geometry(spec).plots.length, 1);
});
