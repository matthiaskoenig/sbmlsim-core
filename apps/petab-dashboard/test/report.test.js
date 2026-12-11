// The plots of the fit report of a result: the specs of sbmlsim-fitplots built from the runs of
// the fit, the evaluation of its best point and the rows of the measurement table, with a note in
// place of a plot which has nothing to show (every start failed, no evaluation) and the message
// of a plot which could not be built.

import path from "node:path";
import { readFileSync } from "node:fs";
import { beforeAll, describe, expect, it } from "vitest";

import { createFitPlots, loadPlot } from "../../../js/plot.mjs";
import { noiseParameters } from "../src/core/noise.js";
import { REPORT_GROUPS, REPORT_PLOTS, remembered, reportFigures, reportInputs } from "../src/core/report.js";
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

/** The midazolam problem with an error model: its summary, an evaluation and its noise parameters. */
const errorModel = (() => {
  const problem = exampleTables("midazolam_error_model");
  // the groups of the noise parameters, as the extension of sbmlsim of its YAML gives them
  const group = (name) => ({ group: name, role: "s" });
  problem.yaml.extensions = { sbmlsim: { parameters: { sigma_s__Cveplasma_mid: group("Cveplasma_mid"), sigma_s__Cveplasma_mid1oh: group("Cveplasma_mid1oh") } } };
  const measured = problem.measurements.rows;
  return {
    summary: {
      parameters: problem.parameters.rows.map(({ parameterId, nominalValue, lowerBound, upperBound }) => ({
        id: parameterId,
        nominal: Number(nominalValue),
        lower: Number(lowerBound),
        upper: Number(upperBound),
      })),
      tables: problem,
    },
    evaluation: {
      llh: 900,
      chi2: 100,
      simulated: measured.map(({ measurement }, k) => Number(measurement) * Math.exp(0.1 * Math.sin(k + 1))),
      sigma: measured.map(() => 0.1),
      logLikelihoods: measured.map(() => 9),
      failures: [],
    },
    noise: noiseParameters(problem),
  };
})();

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
      ["noise-residuals", "quality"],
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
    // the observable table gives the builders the noise of every observable (Perelson's is
    // log-normal), whose residuals they take of the logarithms
    for (const key of ["goodness", "bland-altman", "residuals", "cost", "observables"]) {
      expect(inputs[key].input).toEqual({ measurements: rows, simulated: evaluation.simulated, sigma: evaluation.sigma, observables: tables.observables.rows });
    }
    // the prediction at the times of the measurements: no curves
    expect(inputs.observables.input).not.toHaveProperty("curves");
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

  it("adds the residuals by error group where a group has the noise of several observables", () => {
    const { summary: grouped, evaluation: at, noise } = errorModel;
    const inputs = reportInputs({ summary: grouped, result: resultOf(result.runs, { evaluation: at }), evaluation: at, noise });
    const { input } = inputs["noise-residuals"];
    const measured = grouped.tables.measurements.rows;
    expect(input.title).toBe("Residuals by error group");
    expect(input.measurements).toHaveLength(measured.length);
    expect(new Set(input.measurements.map(({ observableId }) => observableId))).toEqual(new Set(["Cveplasma_mid", "Cveplasma_mid1oh"]));
    // the noise of the observable goes with the measurement, whose observable is its group now
    expect(input.measurements.every(({ noiseDistribution }) => noiseDistribution === "log-normal")).toBe(true);
    expect(input.measurements[0]).toMatchObject({ experimentId: measured[0].experimentId, time: measured[0].time, measurement: measured[0].measurement });
    expect(input.simulated).toEqual(at.simulated);
    expect(input.sigma).toEqual(at.sigma);
  });

  it("leaves out the residuals by error group of measurements whose noise estimates nothing", () => {
    const { summary: grouped, evaluation: at, noise } = errorModel;
    const tables = { ...grouped.tables, observables: { ...grouped.tables.observables, rows: grouped.tables.observables.rows.map((row, k) => (k === 0 ? { ...row, noiseFormula: "sd" } : row)) } };
    const fixed = grouped.tables.observables.rows[0].observableId;
    const kept = grouped.tables.measurements.rows.map(({ observableId }) => observableId !== fixed);
    const { input } = reportInputs({ summary: { ...grouped, tables }, result, evaluation: at, noise: noiseParameters(tables) })["noise-residuals"];
    expect(input.measurements).toHaveLength(kept.filter(Boolean).length);
    expect(input.simulated).toEqual(at.simulated.filter((_, k) => kept[k]));
    expect(input.sigma).toEqual(at.sigma.filter((_, k) => kept[k]));
  });

  it("has no residuals by error group where every group is of one observable, or there is no noise or no evaluation", () => {
    const noise = noiseParameters(tables);
    expect([...noise.keys()]).toEqual(["sd_task0_model0_perelson1_V"]);
    expect(reportInputs({ summary, result, evaluation, noise })).not.toHaveProperty("noise-residuals");
    expect(reportInputs({ summary, result, evaluation })).not.toHaveProperty("noise-residuals");
    const { summary: grouped, noise: groupedNoise } = errorModel;
    const failed = resultOf(result.runs, { evaluation: null, evaluationError: "broke" });
    expect(reportInputs({ summary: grouped, result: failed, evaluation: null, noise: groupedNoise })).not.toHaveProperty("noise-residuals");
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

  /** Every figure is a spec which renders, or a note, never both; the optional plots are there
   * with `optional`. */
  function rendered(figures, { optional = false } = {}) {
    expect(figures.map(({ key }) => key)).toEqual(REPORT_PLOTS.filter((slot) => optional || !slot.optional).map(({ key }) => key));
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

  it("weights the residuals and the cost of a log-normal noise as the ones of the logarithms", () => {
    const figures = rendered(reportFigures({ summary, result, evaluation, fitPlots }));
    expect(figures.residuals.spec.plots[0].y.label).toBe("Weighted residual (ln y - ln f(x)) / σ");
    const points = figures.residuals.spec.plots[0].elements.find(({ id }) => id === "points_0");
    const expected = rows.map((row, k) => (Math.log(Number(row.measurement)) - Math.log(evaluation.simulated[k])) / evaluation.sigma[k]);
    expect(points.y.length).toBe(expected.length);
    points.y.forEach((value, k) => expect(value).toBeCloseTo(expected[k], 10));
    expect(figures.cost.spec.plots[0].x.label).toBe("Cost Σ ((ln y - ln f(x)) / σ)²");
  });

  it("draws the standardized residuals by error group, of the logarithms of a log-normal noise", () => {
    const { summary: grouped, evaluation: at, noise } = errorModel;
    const figures = rendered(reportFigures({ summary: grouped, result: resultOf(result.runs, { evaluation: at }), evaluation: at, noise, fitPlots }), {
      optional: true,
    });
    const figure = figures["noise-residuals"];
    expect(figure).toMatchObject({ title: "Residuals by error group", group: "quality" });
    const [panel] = figure.spec.plots;
    expect(panel.x.label).toBe("Error group");
    expect(panel.x.categories).toEqual(["Cveplasma_mid", "Cveplasma_mid1oh"]);
    expect(panel.y.label).toBe("Weighted residual (ln y - ln f(x)) / σ");
    const points = panel.elements.filter(({ id }) => id.startsWith("points_")).flatMap(({ y }) => y);
    expect(points).toHaveLength(at.simulated.length);
    // ln(y / f) = -0.1 sin(k + 1), over the sigma 0.1
    expect(Math.max(...points.map(Math.abs))).toBeLessThanOrEqual(1 + 1e-9);
  });

  it("builds the plots which place texts by their size in pixels again for a width", () => {
    const figures = rendered(reportFigures({ summary, result, evaluation, fitPlots }));
    const atWidth = REPORT_PLOTS.filter((slot) => slot.atWidth && !slot.optional).map(({ key }) => key);
    expect(atWidth).toEqual(["residuals", "cost", "parameters"]);
    for (const figure of Object.values(figures)) expect(typeof figure.build, figure.key).toBe(atWidth.includes(figure.key) ? "function" : "undefined");
    for (const key of atWidth) {
      for (const width of [360, 1200]) {
        const spec = figures[key].build(width);
        expect(spec.width).toBe(width);
        expect(spec.title).toBe(figures[key].spec.title);
        expect(plot.render(spec)).toMatch(/^<svg/);
      }
    }
  });

  it("builds a figure for a width once, of the eight widths used last", () => {
    const asked = [];
    const build = remembered((width) => {
      asked.push(width);
      return { width };
    });
    const first = build(360);
    // a theme or a height which changes draws the figure of the same width again
    expect(build(360)).toBe(first);
    for (const width of [400, 410, 420, 430, 440, 450, 460]) build(width);
    expect(build(360)).toBe(first);
    expect(asked).toEqual([360, 400, 410, 420, 430, 440, 450, 460]);
    // the ninth width forgets the one used longest ago, 400
    build(470);
    build(400);
    expect(asked.slice(-2)).toEqual([470, 400]);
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
