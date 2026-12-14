// The live figure of a fit: the objective of every iteration of every start (the negative log
// likelihood or log posterior of PEtab, the cost of the optimizer less a constant), a `figure/1`
// spec which plot.wasm draws (`attachFigure`, and `FigureHandle.update` as the values come in).

/** The colour of the best start: the ink of sbmlsim-core (docs/stylesheets/brand.css), which the
 * dark page draws in its light ink (`themed` of layout.js), 16.4:1 on the light and 14.4:1 on the
 * dark card, apart from the colours of the other starts by its weight too. */
export const BEST_COLOR = "#1d2024";

/** The colours of the other starts, which read on a light and on a dark page. */
const COLORS = ["#5c6bc0", "#ef8a3c", "#8e6cc8", "#d65c7a", "#4c9be0", "#9c8f3f", "#4caf50", "#a1887f"];

/** The most starts whose curves the legend lists. */
const LEGEND_MOST = 8;

/** Ticks of whole iterations from 0 to `last`, about six of them at a step of 1, 2 or 5 times a power of ten. */
function iterationTicks(last) {
  const rough = Math.max(1, last / 6);
  const power = 10 ** Math.floor(Math.log10(rough));
  const step = Math.max(1, [1, 2, 5, 10].map((m) => m * power).find((candidate) => candidate >= rough));
  const ticks = [];
  for (let tick = 0; tick <= last; tick += step) ticks.push(tick);
  return ticks;
}

/** The decades of positive values, so a log axis shows the values of the starts and of the optimum. */
function decades(values) {
  const low = values.reduce((a, b) => Math.min(a, b), Infinity);
  const high = values.reduce((a, b) => Math.max(a, b), -Infinity);
  return Math.max(1, Math.ceil(Math.log10(high / low)) + 1);
}

/**
 * The figure of the objective against the iteration of every start.
 *
 * @param {ArrayLike<number|null>[]} traces the objectives of every start by iteration, a hole or a
 *   value which is no finite number where none is known
 * @param {{best?: number, width?: number, height?: number}} [options] the start to stress, and
 *   the size of the figure in pixels
 * @returns {object|null} the spec, `null` while no start has a value
 */
export function progressSpec(traces, { best, width = 640, height = 300 } = {}) {
  const elements = [];
  const values = [];
  let last = 1;
  for (const [start, trace] of Array.from(traces).entries()) {
    const x = [];
    const y = [];
    for (let k = 0; k < (trace?.length ?? 0); k += 1) {
      const value = trace[k];
      if (typeof value !== "number" || !Number.isFinite(value)) continue;
      x.push(k);
      y.push(value);
    }
    if (x.length === 0) continue;
    for (const value of y) values.push(value);
    last = Math.max(last, x.at(-1));
    const stressed = start === best;
    elements.push({
      id: `start-${start + 1}`,
      kind: "curve",
      label: `start ${start + 1}`,
      x,
      y,
      style: {
        color: stressed ? BEST_COLOR : COLORS[start % COLORS.length],
        opacity: stressed ? 1 : 0.75,
        line: { type: "solid", width: stressed ? 2.5 : 1.4 },
        marker: { type: x.length === 1 ? "circle" : "none" },
      },
    });
  }
  if (elements.length === 0) return null;
  const log = values.every((value) => value > 0);
  return {
    contract: "figure/1",
    width,
    height,
    grid: { rows: 1, columns: 1 },
    plots: [
      {
        id: "objective",
        row: 0,
        column: 0,
        x: { label: "iteration", min: 0, max: last, ticks: iterationTicks(last) },
        y: log
          ? { label: "objective", scale: "log", grid: true, max_decades: decades(values) }
          : { label: "objective", scale: "linear", grid: true },
        legend: Array.from(traces).length <= LEGEND_MOST,
        legend_loc: "upper_right",
        elements,
      },
    ],
  };
}
