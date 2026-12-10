// The runtime of the page: the URLs of the inline host and of the wasm (`public/runtime/`, next
// to the page whatever its path), the worker of the fit, and the renderer of the figures, each
// loaded once when it is first needed and not with the page.

/** The URL of a file of the runtime. */
export function runtimeUrl(name = "") {
  return new URL(`runtime/${name}`, document.baseURI).href;
}

let host = null;

/** The inline host of sbmlsim-core on this thread, for `loadPlot` and `attachFigure`. */
export function loadHost() {
  host ??= new Promise((resolve, reject) => {
    if (window.sbmlsimCore) {
      resolve(window.sbmlsimCore);
      return;
    }
    const script = document.createElement("script");
    script.src = runtimeUrl("sbmlsim-core.js");
    script.onload = () => resolve(window.sbmlsimCore);
    script.onerror = () => {
      host = null;
      reject(new Error("The engine of the dashboard did not load: its runtime is missing (npm run assets)."));
    };
    document.head.append(script);
  });
  return host;
}

let plot = null;

/** The renderer of the figures, `plot.wasm`: a new one where a failure broke the one before. */
export async function loadRenderer() {
  if (plot && (await plot.catch(() => null))?.broken) plot = null;
  plot ??= loadHost()
    .then((core) => core.loadPlot(runtimeUrl("plot.wasm")))
    .catch((error) => {
      plot = null;
      throw error;
    });
  return plot;
}
