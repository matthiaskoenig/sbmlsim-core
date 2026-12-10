// The seam of the plots of the fit report: the figures of a fit result as `figure/1` specs.
//
// The plots are built in Rust by `sbmlsim-fitplots` (its JS binding, `createFitPlots`), so the
// report of sbmlsim and the dashboard draw the same plots; until it is wired here the dashboard
// shows the slots of `REPORT_PLOTS` as placeholders. `reportFigures` is the one function the
// results view calls, with the result of the fit and the evaluation of its best point.

/** The plots of the fit report, in the order the results view shows them. */
export const REPORT_PLOTS = [
  { key: "waterfall", title: "Waterfall", note: "the objective of every start, sorted" },
  { key: "traces", title: "Optimizer traces", note: "the objective of every iteration of every start" },
  { key: "goodness", title: "Goodness of fit", note: "the prediction against the measurement" },
  { key: "bland-altman", title: "Bland-Altman", note: "the difference against the mean" },
  { key: "residuals", title: "Residuals", note: "the residuals of every observable" },
  { key: "cost-groups", title: "Cost per group", note: "the cost of every measurement group" },
  { key: "parameters", title: "Parameters", note: "the fitted values against their bounds" },
  { key: "observables", title: "Observables", note: "the data and the prediction of the best fit" },
];

/**
 * The figures of the fit report of a result.
 *
 * @param {object} input
 * @param {object} input.summary the summary of the problem (`summaryOf`)
 * @param {object} input.result the result of `runFit`: its `runs` with their `trace`, its `best`
 * @param {object|null} input.evaluation the evaluation of the best point (`simulated`, `sigma`,
 *   `logLikelihoods` by measurement, `llh`, `chi2`), `null` without one
 * @returns {Promise<{key: string, title: string, spec: object}[]>} the figures, each with the
 *   `key` of its slot of `REPORT_PLOTS`; none until `sbmlsim-fitplots` is wired here
 */
export async function reportFigures({ summary, result, evaluation }) {
  void summary;
  void result;
  void evaluation;
  return [];
}
