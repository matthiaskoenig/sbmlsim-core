// The plots of a view share one dialog of the full window and one error of their downloads: the
// view provides them (`providePlots`), its grids of plots (`PlotGrid`) and its dialog
// (`PlotDialog`) inject them.

import { inject, provide, ref, shallowRef } from "vue";

import { downloadBlob, fileName, pngOf } from "./download.js";
import { loadRenderer } from "./runtime.js";

const KEY = Symbol("plots");

/**
 * Provides the plots of a view: the figure expanded to the full window, the error of the last
 * download, and the actions which change them.
 *
 * @param {() => string} title the title of the problem, the start of the names of the files
 */
export function providePlots(title) {
  const expanded = shallowRef(null);
  const downloadError = ref(null);

  /** Downloads a plot as SVG or PNG, as its builder lays it out for a report, with its title. */
  async function download(figure, format) {
    downloadError.value = null;
    try {
      const plot = await loadRenderer();
      const svg = plot.render(figure.spec);
      const name = fileName(title(), figure.key);
      if (format === "svg") downloadBlob(new Blob([svg], { type: "image/svg+xml" }), `${name}.svg`);
      else downloadBlob(await pngOf(svg, plot.geometry(figure.spec)), `${name}.png`);
    } catch (error) {
      downloadError.value = { title: `${figure.title} could not be downloaded as ${format.toUpperCase()}`, message: error.message };
    }
  }

  const plots = {
    expanded,
    downloadError,
    download,
    expand: (figure) => (expanded.value = figure),
    collapse: () => {
      expanded.value = null;
      downloadError.value = null;
    },
  };
  provide(KEY, plots);
  return plots;
}

/** The plots of the view, see `providePlots`. */
export const usePlots = () => inject(KEY);
