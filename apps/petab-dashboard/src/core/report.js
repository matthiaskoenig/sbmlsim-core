// The plots of the fit report of a result as `figure/1` specs, built in Rust by `sbmlsim-fitplots`
// (its JS binding, `createFitPlots` of plot.wasm), so the report of sbmlsim and the dashboard
// draw the same plots. `reportInputs` gives the input of every plot (see docs/fitplots.md), or a
// note where it has nothing to show; `reportFigures` builds them.

import { measurementGroups, noiseDistributions } from "./noise.js";

/** The groups of the report, in the order of the results view. */
export const REPORT_GROUPS = [
  { key: "optimization", title: "Optimization" },
  { key: "quality", title: "Fit quality" },
  { key: "parameters", title: "Parameters and observables" },
];

/** The plots of the report: their slot, the builder of `createFitPlots` and their group; an
 * `optional` one is left out where it has nothing to add. The builder of a plot `atWidth` places
 * texts by their size in pixels (the shares of the costs, the values of the parameters, the
 * rotation of the labels of the groups), so the plot is built again for the width it is drawn at
 * (the `width` of its input, see docs/fitplots.md). */
export const REPORT_PLOTS = [
  { key: "waterfall", builder: "waterfall", group: "optimization", title: "Waterfall" },
  { key: "traces", builder: "traces", group: "optimization", title: "Optimizer traces" },
  { key: "goodness", builder: "goodnessOfFit", group: "quality", title: "Goodness of fit" },
  { key: "bland-altman", builder: "blandAltman", group: "quality", title: "Bland-Altman" },
  { key: "residuals", builder: "residualBoxplot", group: "quality", title: "Residuals", atWidth: true },
  { key: "noise-residuals", builder: "residualBoxplot", group: "quality", title: "Residuals by error group", optional: true, atWidth: true },
  { key: "cost", builder: "costBar", group: "quality", title: "Cost per observable", atWidth: true },
  { key: "parameters", builder: "parameters", group: "parameters", title: "Parameters", atWidth: true },
  { key: "observables", builder: "observables", group: "parameters", title: "Observables" },
];

/** The plots of the evaluation of the best point. */
const EVALUATED = ["goodness", "bland-altman", "residuals", "cost", "observables"];

/**
 * The input of the residuals by error group (`core/noise.js`): the measurements whose noise
 * estimates a parameter, each with its error group as its observable and the noise of its
 * observable as its own, so the box plot of the residuals has a box per group. `null` where every
 * group is the noise of one observable, whose box the residuals per observable have already.
 */
function groupedResiduals({ tables, simulated, sigma, noise }) {
  const measurements = tables.measurements.rows;
  const groups = measurementGroups(tables, noise);
  const observables = new Map();
  groups.forEach((group, k) => {
    if (group === null) return;
    if (!observables.has(group)) observables.set(group, new Set());
    observables.get(group).add(measurements[k].observableId);
  });
  if (![...observables.values()].some((of) => of.size > 1)) return null;
  const distributions = noiseDistributions(measurements, tables.observables?.rows ?? []);
  const kept = groups.flatMap((group, k) => (group === null ? [] : [k]));
  return {
    measurements: kept.map((k) => ({ ...measurements[k], observableId: groups[k], noiseDistribution: distributions[k] })),
    simulated: kept.map((k) => simulated[k]),
    sigma: kept.map((k) => sigma[k]),
    observables: [],
    title: "Residuals by error group",
    group_label: "Error group",
  };
}

/**
 * The input of every plot of the report, by its key: `{ input }`, or `{ note }` with why the plot
 * has nothing to show; an optional plot with nothing to add has no key.
 *
 * @param {object} options
 * @param {object} options.summary the summary of the problem (`summaryOf`): its estimated
 *   `parameters` and its `tables`, whose measurement rows are in the order of the evaluation and
 *   whose observable rows give the noise distribution of every observable
 * @param {object} options.result the result of the fit: its `runs` with their `trace`, its `best`
 *   and the `evaluationError` of a best point which could not be evaluated
 * @param {object|null} options.evaluation the evaluation of the best point (`simulated`, `sigma`)
 * @param {object[]|null} [options.curves] the dense prediction of the best point for the
 *   observables, `{ observable, experiment, time, values }` per curve; without, the observables
 *   show the prediction at the times of the measurements
 * @param {Map<string, object>|null} [options.noise] the noise parameters of the problem
 *   (`noiseParameters`), whose error groups get their residuals
 * @returns {Record<string, {input?: object, note?: string}>}
 */
export function reportInputs({ summary, result, evaluation, curves = null, noise = null }) {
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
  // the observable table gives the noise of every observable, whose residuals the builders
  // take of the logarithms for a log-normal or log-laplace noise, as PEtab does
  const { simulated, sigma } = evaluation;
  const input = { measurements: summary.tables.measurements.rows, simulated, sigma, observables: summary.tables.observables?.rows ?? [] };
  for (const key of EVALUATED) inputs[key] = { input };
  // the seam of the dense prediction: the curves replace the prediction at the measured times
  if (curves) inputs.observables = { input: { ...input, curves } };
  const grouped = noise?.size > 0 ? groupedResiduals({ tables: summary.tables, simulated, sigma, noise }) : null;
  if (grouped) inputs["noise-residuals"] = { input: grouped };
  return inputs;
}

/** The number of widths whose figures `remembered` keeps, the ones used last. */
const REMEMBERED = 8;

/**
 * The build of a figure for a width which keeps the figures of the last widths it was built for:
 * a change of the theme or of the height, or a card which returns to its width, draws a figure
 * built already instead of building it again from its input.
 *
 * @param {(width: number) => object} build the spec of the builder for a width
 * @returns {(width: number) => object} the same, remembered
 */
export function remembered(build) {
  const specs = new Map();
  return (width) => {
    const spec = specs.has(width) ? specs.get(width) : build(width);
    // the last one used is the last one forgotten
    specs.delete(width);
    specs.set(width, spec);
    if (specs.size > REMEMBERED) specs.delete(specs.keys().next().value);
    return spec;
  };
}

/**
 * The figures of the fit report of a result, in the order of `REPORT_PLOTS`: each its `key`,
 * `title` and `group`, and its `spec`, or the `note` of a plot with nothing to show, or the
 * `error` of a plot which could not be built. A plot `atWidth` has the `build` of its spec for
 * the width it is drawn at as well.
 *
 * @param {object} options the options of `reportInputs` and
 * @param {Record<string, (input: object) => object>} options.fitPlots the builders of
 *   `createFitPlots({ plot })`
 * @returns {{key: string, title: string, group: string, spec: object|null, note: string|null,
 *   error: string|null, build?: (width: number) => object}[]}
 */
export function reportFigures({ summary, result, evaluation, curves = null, noise = null, fitPlots }) {
  const inputs = reportInputs({ summary, result, evaluation, curves, noise });
  return REPORT_PLOTS.filter(({ key }) => inputs[key]).map(({ key, builder, group, title, atWidth }) => {
    const figure = { key, title, group, spec: null, note: null, error: null };
    const { input, note } = inputs[key];
    if (note) return { ...figure, note };
    try {
      const spec = fitPlots[builder](input);
      if (!atWidth) return { ...figure, spec };
      return { ...figure, spec, build: remembered((width) => fitPlots[builder]({ ...input, width })) };
    } catch (error) {
      return { ...figure, error: error.message };
    }
  });
}
