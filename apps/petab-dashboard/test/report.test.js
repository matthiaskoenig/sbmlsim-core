// The plots of the fit report of a result: the specs of sbmlsim-fitplots built from the runs of
// the fit, the evaluation of its best point and the rows of the measurement table, with a note in
// place of a plot which has nothing to show (every start failed, no evaluation) and the message
// of a plot which could not be built.

import path from "node:path";
import { readFileSync } from "node:fs";
import { beforeAll, describe, expect, it } from "vitest";

import { createFitPlots, loadPlot } from "../../../js/plot.mjs";
import { REPORT_GROUPS, REPORT_PLOTS, reportFigures, reportInputs } from "../src/core/report.js";
import { exampleTables, runtimeDir } from "./helpers.js";

const tables = exampleTables("Perelson_Science1996");
const rows = tables.measurements.rows;

/** A summary of Perelson as `summaryOf` gives it, with two estimated parameters. */
const summary = {
  parameters: [
    { id: "c", nominal: 3, lower: 0.01, upper: 100 },
    { id: "delta", nominal: 0.5, lower: 0.001, upper: 10 },
  ],
  tables,
};

function run(index, objective, { status = "RelativeCostTolerance", x = [2.5, 0.4], trace = [objective + 9, objective + 1, objective] } = {}) {
  const failed = status === "Failed";
  return {
    index,
    x,
    objective,
    cost: objective + 3,
    offset: 3,
    iterations: Math.max(0, trace.length - 1),
    status,
    converged: status === "RelativeCostTolerance",
    trace: failed ? [] : trace.map((value) => value + 3),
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
  const finite = runs.filter(({ objective }) => Number.isFinite(objective));
  const best = finite.length > 0 ? finite.reduce((a, b) => (b.objective < a.objective ? b : a)) : runs[0];
  return { best, runs, stopped: false, seconds: 1, evaluation, evaluationError: null, ...extra };
}

const result = resultOf([run(0, 12), run(1, 14, { status: "MaxIterationsReached" }), run(2, Infinity, { status: "Failed" })]);

describe("the groups of the report", () => {
  it("are Optimization, Fit quality and Parameters and observables, every plot in one", () => {
    expect(REPORT_GROUPS.map(({ title }) => title)).toEqual(["Optimization", "Fit quality", "Parameters and observables"]);
    expect(REPORT_PLOTS.map(({ key, group }) => [key, group])).toEqual([
      ["waterfall", "optimization"],
      ["traces", "optimization"],
      ["goodness", "quality"],
      ["bland-altman", "quality"],
      ["residuals", "quality"],
      ["cost", "quality"],
      ["parameters", "parameters"],
      ["observables", "parameters"],
    ]);
  });
});

describe("reportInputs", () => {
  it("gives the runs, the parameters and the evaluation with the rows of the measurements", () => {
    const inputs = reportInputs({ summary, result, evaluation });
    expect(inputs.waterfall).toEqual({ input: { runs: result.runs } });
    expect(inputs.traces).toEqual({ input: { runs: result.runs } });
    expect(inputs.parameters.input).toEqual({
      parameters: ["c", "delta"],
      lower: [0.01, 0.001],
      upper: [100, 10],
      nominal: [3, 0.5],
      x: [2.5, 0.4],
      runs: result.runs,
    });
    // Perelson's noise is log-normal: its sigma is the one of the logarithm of a measurement,
    // which weights no difference of the measurement and the prediction themselves
    for (const key of ["goodness", "bland-altman", "observables"]) {
      expect(inputs[key].input).toEqual({ measurements: rows, simulated: evaluation.simulated, sigma: rows.map(() => null) });
    }
    for (const key of ["residuals", "cost"]) {
      expect(inputs[key].input).toEqual({
        measurements: rows.map((row) => ({ ...row, measurement: Math.log(Number(row.measurement)) })),
        simulated: evaluation.simulated.map(Math.log),
        sigma: evaluation.sigma,
      });
    }
    // the prediction at the times of the measurements: no curves
    expect(inputs.observables.input).not.toHaveProperty("curves");
  });

  it("gives the measurements of a normal noise and their sigma as they are", () => {
    const normal = {
      ...summary,
      tables: { ...tables, observables: { ...tables.observables, rows: tables.observables.rows.map((row) => ({ ...row, noiseDistribution: "" })) } },
    };
    const inputs = reportInputs({ summary: normal, result, evaluation });
    for (const key of ["goodness", "bland-altman", "residuals", "cost", "observables"]) {
      expect(inputs[key].input).toEqual({ measurements: rows, simulated: evaluation.simulated, sigma: evaluation.sigma });
    }
  });

  it("gives the logarithms of a log-normal noise no value where a measurement or a prediction is not positive", () => {
    const simulated = evaluation.simulated.map((value, k) => (k === 0 ? 0 : k === 1 ? null : value));
    const zero = rows.map((row, k) => (k === 2 ? { ...row, measurement: "0" } : row));
    const inputs = reportInputs({ summary: { ...summary, tables: { ...tables, measurements: { ...tables.measurements, rows: zero } } }, result, evaluation: { ...evaluation, simulated } });
    const { measurements, simulated: logs } = inputs.residuals.input;
    expect(logs.slice(0, 2)).toEqual([null, null]);
    expect(measurements[2].measurement).toBeNull();
    expect(logs[3]).toBeCloseTo(Math.log(simulated[3]), 12);
  });

  it("draws the observables with the dense curves of the prediction when there are", () => {
    const curves = [{ observable: "obs_V", experiment: "e0", time: [0, 1, 2, 3], values: [5, 4, 3, 2] }];
    const inputs = reportInputs({ summary, result, evaluation, curves });
    expect(inputs.observables.input.curves).toBe(curves);
    expect(inputs.goodness.input).not.toHaveProperty("curves");
  });

  it("notes the plots of the evaluation of a best point which could not be evaluated", () => {
    const failed = resultOf(result.runs, { evaluation: null, evaluationError: "the evaluation broke" });
    const inputs = reportInputs({ summary, result: failed, evaluation: null });
    for (const key of ["goodness", "bland-altman", "residuals", "cost", "observables"]) {
      expect(inputs[key]).toEqual({ note: "The best point could not be evaluated: the evaluation broke" });
    }
    expect(inputs.waterfall.input).toBeDefined();
    expect(inputs.parameters.input).toBeDefined();
    expect(reportInputs({ summary, result: { ...failed, evaluationError: null }, evaluation: null }).goodness).toEqual({
      note: "The best point was not evaluated.",
    });
  });

  it("notes every plot of a best fit when every start failed, and keeps the starts", () => {
    const failed = resultOf([run(0, Infinity, { status: "Failed" }), run(1, Number.NaN, { status: "Failed" })]);
    const inputs = reportInputs({ summary, result: failed, evaluation: failed.evaluation });
    expect(inputs.waterfall.input.runs).toHaveLength(2);
    expect(inputs.traces.input.runs).toHaveLength(2);
    for (const key of ["parameters", "goodness", "bland-altman", "residuals", "cost", "observables"]) {
      expect(inputs[key]).toEqual({ note: "Every start failed: there is no best fit." });
    }
  });
});

const runtime = runtimeDir();

describe.skipIf(runtime === null)("reportFigures through plot.wasm", () => {
  let plot;
  let fitPlots;

  beforeAll(async () => {
    plot = await loadPlot(readFileSync(path.join(runtime, "plot.wasm")));
    fitPlots = createFitPlots({ plot });
  });

  /** Every figure is a spec which renders, or a note, never both. */
  function rendered(figures) {
    expect(figures.map(({ key }) => key)).toEqual(REPORT_PLOTS.map(({ key }) => key));
    for (const figure of figures) {
      if (figure.spec) {
        expect(figure.note).toBeNull();
        expect(figure.error).toBeNull();
        expect(plot.render(figure.spec)).toMatch(/^<svg/);
      }
    }
    return Object.fromEntries(figures.map((figure) => [figure.key, figure]));
  }

  it("builds the eight plots of a fit, each with the title and the group of its slot", () => {
    const figures = rendered(reportFigures({ summary, result, evaluation, fitPlots }));
    for (const figure of Object.values(figures)) {
      const slot = REPORT_PLOTS.find(({ key }) => key === figure.key);
      expect(figure).toMatchObject({ title: slot.title, group: slot.group });
      expect(figure.spec.contract).toBe("figure/1");
    }
    expect(figures.waterfall.spec.title).toBe("Waterfall");
    // the failed start is marked, not dropped
    expect(figures.waterfall.spec.plots[0].elements.map(({ id }) => id)).toContain("failed");
  });

  it("shows every decade of the traces, which a fit from a far start spans more than six of", () => {
    const far = resultOf([run(0, 12, { trace: [1e14, 1e9, 1e4, 12] }), run(1, 14)]);
    const figures = rendered(reportFigures({ summary, result: far, evaluation, fitPlots }));
    const { y } = figures.traces.spec.plots[0];
    expect(y.scale).toBe("log");
    // the costs, the objectives with the offset 3, from 15 to 1e14 + 3
    expect(y.max_decades).toBe(14);
  });

  it("builds the plots of a single start", () => {
    const single = resultOf([run(0, 12)]);
    const figures = rendered(reportFigures({ summary, result: single, evaluation, fitPlots }));
    expect(Object.values(figures).every(({ spec }) => spec !== null)).toBe(true);
  });

  it("builds the plots of a best point whose simulations failed in part", () => {
    const partial = { ...evaluation, simulated: evaluation.simulated.map((value, k) => (k % 3 === 0 ? null : value)) };
    const figures = rendered(reportFigures({ summary, result: { ...result, evaluation: partial }, evaluation: partial, fitPlots }));
    expect(Object.values(figures).every(({ spec }) => spec !== null)).toBe(true);
  });

  it("draws the dense curve of the prediction in the observables", () => {
    const observable = rows[0].observableId;
    const experiment = rows[0].experimentId;
    const time = Array.from({ length: 50 }, (_, k) => k / 10);
    const curves = [{ observable, experiment, time, values: time.map((t) => 1e5 * Math.exp(-t)) }];
    const figures = rendered(reportFigures({ summary, result, evaluation, fitPlots, curves }));
    const fit = figures.observables.spec.plots[0].elements.find(({ id }) => id.startsWith("fit_"));
    expect(fit.x).toHaveLength(50);
  });

  it("gives a note in place of a plot with nothing to show", () => {
    const failed = resultOf([run(0, Infinity, { status: "Failed" })], { evaluation: null, evaluationError: "every start failed" });
    const figures = rendered(reportFigures({ summary, result: failed, evaluation: null, fitPlots }));
    expect(figures.waterfall.spec).not.toBeNull();
    expect(figures.parameters).toMatchObject({ spec: null, note: "Every start failed: there is no best fit.", error: null });
  });

  it("gives the message of a plot which could not be built instead of throwing", () => {
    const short = { ...evaluation, simulated: [1, 2] };
    const figures = rendered(reportFigures({ summary, result, evaluation: short, fitPlots }));
    expect(figures.goodness.spec).toBeNull();
    expect(figures.goodness.error).toMatch(/simulated/);
    expect(figures.waterfall.spec).not.toBeNull();
  });
});
