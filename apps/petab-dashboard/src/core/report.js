// The plots of the fit report of a result as `figure/1` specs, built in Rust by `sbmlsim-fitplots`
// (its JS binding, `createFitPlots` of plot.wasm), so the report of sbmlsim and the dashboard
// draw the same plots. `reportInputs` gives the input of every plot (see docs/fitplots.md), or a
// note where it has nothing to show; `reportFigures` builds them.

/** The groups of the report, in the order of the results view. */
export const REPORT_GROUPS = [
  { key: "optimization", title: "Optimization" },
  { key: "quality", title: "Fit quality" },
  { key: "parameters", title: "Parameters and observables" },
];

/** The plots of the report: their slot, the builder of `createFitPlots` and their group. */
export const REPORT_PLOTS = [
  { key: "waterfall", builder: "waterfall", group: "optimization", title: "Waterfall" },
  { key: "traces", builder: "traces", group: "optimization", title: "Optimizer traces" },
  { key: "goodness", builder: "goodnessOfFit", group: "quality", title: "Goodness of fit" },
  { key: "bland-altman", builder: "blandAltman", group: "quality", title: "Bland-Altman" },
  { key: "residuals", builder: "residualBoxplot", group: "quality", title: "Residuals" },
  { key: "cost", builder: "costBar", group: "quality", title: "Cost per observable" },
  { key: "parameters", builder: "parameters", group: "parameters", title: "Parameters" },
  { key: "observables", builder: "observables", group: "parameters", title: "Observables" },
];

/** The plots of the evaluation of the best point. */
const EVALUATED = ["goodness", "bland-altman", "residuals", "cost", "observables"];

/**
 * The input of every plot of the report, by its key: `{ input }`, or `{ note }` with why the plot
 * has nothing to show.
 *
 * @param {object} options
 * @param {object} options.summary the summary of the problem (`summaryOf`): its estimated
 *   `parameters` and its `tables`, whose measurement rows are in the order of the evaluation
 * @param {object} options.result the result of the fit: its `runs` with their `trace`, its `best`
 *   and the `evaluationError` of a best point which could not be evaluated
 * @param {object|null} options.evaluation the evaluation of the best point (`simulated`, `sigma`)
 * @param {object[]|null} [options.curves] the dense prediction of the best point for the
 *   observables, `{ observable, experiment, time, values }` per curve; without, the observables
 *   show the prediction at the times of the measurements
 * @returns {Record<string, {input?: object, note?: string}>}
 */
export function reportInputs({ summary, result, evaluation, curves = null }) {
  const { runs } = result;
  const inputs = { waterfall: { input: { runs } }, traces: { input: { runs } } };
  const anyFinite = runs.some(({ objective }) => Number.isFinite(objective));
  if (!anyFinite) {
    const note = { note: "Every start failed: there is no best fit." };
    for (const key of ["parameters", ...EVALUATED]) inputs[key] = note;
    return inputs;
  }
  const parameters = summary.parameters;
  inputs.parameters = {
    input: {
      parameters: parameters.map(({ id }) => id),
      lower: parameters.map(({ lower }) => lower),
      upper: parameters.map(({ upper }) => upper),
      nominal: parameters.map(({ nominal }) => nominal),
      x: Array.from(result.best.x),
      runs,
    },
  };
  if (!evaluation) {
    const note = {
      note: result.evaluationError ? `The best point could not be evaluated: ${result.evaluationError}` : "The best point was not evaluated.",
    };
    for (const key of EVALUATED) inputs[key] = note;
    return inputs;
  }
  const { linear, weighted } = evaluatedInputs(summary.tables, evaluation);
  for (const key of ["goodness", "bland-altman", "observables"]) inputs[key] = { input: linear };
  for (const key of ["residuals", "cost"]) inputs[key] = { input: weighted };
  // the seam of the dense prediction: the curves replace the prediction at the measured times
  if (curves) inputs.observables = { input: { ...linear, curves } };
  return inputs;
}

/** The noise distributions of PEtab of the logarithm of a measurement. */
const LOGARITHMIC = new Set(["log-normal", "log-laplace"]);

/** The natural logarithm of a positive number, `null` for any other value. */
function ln(value) {
  const number = value === null || value === undefined || value === "" ? Number.NaN : Number(value);
  return number > 0 && Number.isFinite(number) ? Math.log(number) : null;
}

/**
 * The inputs of the plots of the evaluation: `linear`, the measurements and the prediction as
 * they are, and `weighted`, the ones the sigma of their noise weights. The sigma of a log-normal
 * or log-laplace noise is the one of the logarithm of a measurement: the weighted residuals and
 * the cost of such measurements are the ones of their logarithms, as the likelihood of PEtab
 * takes them, and their sigma draws no error bar on the linear axes of the other plots.
 */
function evaluatedInputs(tables, evaluation) {
  const rows = tables.measurements.rows;
  const { simulated, sigma } = evaluation;
  const noise = new Map((tables.observables?.rows ?? []).map((row) => [row.observableId, String(row.noiseDistribution ?? "").trim()]));
  const logarithmic = rows.map((row) => LOGARITHMIC.has(noise.get(row.observableId)));
  if (!logarithmic.some(Boolean)) {
    const plain = { measurements: rows, simulated, sigma };
    return { linear: plain, weighted: plain };
  }
  const values = Array.from(simulated);
  return {
    linear: { measurements: rows, simulated, sigma: Array.from(sigma, (value, k) => (logarithmic[k] ? null : value)) },
    weighted: {
      measurements: rows.map((row, k) => (logarithmic[k] ? { ...row, measurement: ln(row.measurement) } : row)),
      simulated: values.map((value, k) => (logarithmic[k] ? ln(value) : value)),
      sigma,
    },
  };
}

/**
 * The traces with every decade of their costs: a log axis shows six decades below its largest
 * value where it is not told otherwise, and the builder does not tell it, so the end of a fit
 * from a far start (a cost of 1e14 at the start, 1e2 at the end) would be cut off.
 */
function everyDecade(spec, runs) {
  const plot = spec.plots[0];
  if (plot?.y?.scale !== "log" || plot.y.max_decades !== undefined) return spec;
  let low = Infinity;
  let high = -Infinity;
  for (const { trace } of runs) {
    for (const cost of trace) {
      if (Number.isFinite(cost) && cost > 0) {
        low = Math.min(low, cost);
        high = Math.max(high, cost);
      }
    }
  }
  if (!(high > low)) return spec;
  const decades = Math.max(1, Math.ceil(Math.log10(high / low)) + 1);
  return { ...spec, plots: [{ ...plot, y: { ...plot.y, max_decades: decades } }, ...spec.plots.slice(1)] };
}

/**
 * The figures of the fit report of a result, in the order of `REPORT_PLOTS`: each its `key`,
 * `title` and `group`, and its `spec`, or the `note` of a plot with nothing to show, or the
 * `error` of a plot which could not be built.
 *
 * @param {object} options the options of `reportInputs` and
 * @param {Record<string, (input: object) => object>} options.fitPlots the builders of
 *   `createFitPlots({ plot })`
 * @returns {{key: string, title: string, group: string, spec: object|null, note: string|null,
 *   error: string|null}[]}
 */
export function reportFigures({ summary, result, evaluation, curves = null, fitPlots }) {
  const inputs = reportInputs({ summary, result, evaluation, curves });
  return REPORT_PLOTS.map(({ key, builder, group, title }) => {
    const figure = { key, title, group, spec: null, note: null, error: null };
    const { input, note } = inputs[key];
    if (note) return { ...figure, note };
    try {
      const spec = fitPlots[builder](input);
      return { ...figure, spec: key === "traces" ? everyDecade(spec, input.runs) : spec };
    } catch (error) {
      return { ...figure, error: error.message };
    }
  });
}
