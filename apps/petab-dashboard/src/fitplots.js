// The builders of the plots of a fit (`createFitPlots` of the host with plot.wasm), made once.

import { loadHost, loadRenderer } from "./runtime.js";

let builders = null;

/** The builders of `createFitPlots`, loaded with the host and the renderer at the first call. */
export function loadFitPlots() {
  builders ??= Promise.all([loadHost(), loadRenderer()])
    .then(([core, plot]) => core.createFitPlots({ plot }))
    .catch((error) => {
      builders = null;
      throw error;
    });
  return builders;
}
