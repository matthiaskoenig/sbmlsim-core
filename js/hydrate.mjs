// The page script of a static report: every `<figure data-figure="KEY">` carries the spec of a
// figure, and `hydrateFigures` attaches the interaction layer (`figure.mjs`) to it. A figure
// carries its `figure/1` spec in one of two ways:
//
// - inline, as a direct child `<script type="application/json" data-figure-spec="KEY">` (`</`
//   escaped as `<\/`, which JSON reads back), which attaches when the page loads;
// - beside the page, as `data-figure-spec-src="URL"` of the figure, a classic script which calls
//   `figureSpec(document.currentScript, spec)` (`sbmlsimCore.figureSpec` of the inline build).
//   Such a figure attaches when it comes near the viewport, so a page of many figures carries
//   the numbers of none of them and loads the numbers of the figures which are read.
//
// A figure whose spec does not load, parse or render keeps its static SVG, and one `console.warn`
// names its key. An attached figure carries `data-hydrated`, so a second call skips it.
//
//   const handles = await hydrateFigures(document, { wasm: bytes });   // or `{ plot }`

import { attachFigure } from "./figure.mjs";
import { loadPlot } from "./plot.mjs";

/** The attribute of a figure whose spec is a script beside the page. */
const SPEC_SRC = "data-figure-spec-src";

/** How far outside the viewport the spec of a figure is loaded. */
const MARGIN = "600px";

/** The figures of the scripts of their specs which are on their way, by the script element. */
const pending = new WeakMap();

/**
 * Attaches the figure of a spec which a script beside the page carries.
 *
 * The scripts `hydrateFigures` injects call it, with the script element of their own call
 * (`document.currentScript`), which says which figure the spec is of; a call of another script is
 * ignored with one `console.warn`.
 *
 * @param {Element | null} script the script element which carries the spec
 * @param {object} spec the `figure/1` spec
 * @returns {import("./figure.mjs").FigureHandle | null} the handle of the figure, `null` when it
 *   stays static
 */
export function figureSpec(script, spec) {
  const entry = script && pending.get(script);
  if (!entry) {
    console.warn("a spec of a figure arrived without its figure");
    return null;
  }
  pending.delete(script);
  script.remove();
  return attach(entry.figure, entry.plot, spec);
}

/** Attaches `figure`, which keeps its static SVG when its spec does not render. */
function attach(figure, plot, spec) {
  const key = figure.getAttribute("data-figure");
  try {
    const handle = attachFigure(figure, plot, spec);
    figure.setAttribute("data-hydrated", "");
    return handle;
  } catch (error) {
    console.warn(`figure ${key} stays static: ${error?.message ?? error}`);
    return null;
  }
}

/** Loads the spec of `figure` beside the page, which attaches it (`figureSpec`). */
function load(figure, plot, document) {
  const key = figure.getAttribute("data-figure");
  const url = figure.getAttribute(SPEC_SRC);
  const script = document.createElement("script");
  pending.set(script, { figure, plot });
  script.addEventListener("error", () => {
    pending.delete(script);
    script.remove();
    console.warn(`figure ${key} stays static: its spec '${url}' did not load`);
  });
  script.src = url;
  script.async = true;
  (document.head ?? document.body ?? document.documentElement).append(script);
  return script;
}

/**
 * Loads the specs of `figures` when they come near the viewport, at once without an observer.
 *
 * @param {Element[]} figures the figures whose spec is beside the page
 * @param {import("./plot.mjs").Plot} plot the renderer
 * @param {Document} document the document of the page
 */
function observe(figures, plot, document) {
  if (typeof IntersectionObserver !== "function") {
    for (const figure of figures) load(figure, plot, document);
    return;
  }
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        observer.unobserve(entry.target);
        load(entry.target, plot, document);
      }
    },
    { rootMargin: MARGIN },
  );
  for (const figure of figures) observer.observe(figure);
}

/**
 * Attaches every figure of a report under `root`.
 *
 * @param {Document | Element} [root] where to look, the document by default
 * @param {object} [options]
 * @param {*} [options.wasm] the source of `plot.wasm` (see `loadPlot`)
 * @param {import("./plot.mjs").Plot} [options.plot] a renderer to reuse instead of `wasm`
 * @returns {Promise<import("./figure.mjs").FigureHandle[]>} the handles of the figures which
 *   attached from their inline spec; a figure whose spec is beside the page attaches later
 */
export async function hydrateFigures(root = globalThis.document, options = {}) {
  const figures = [...root.querySelectorAll("figure[data-figure]:not([data-hydrated])")];
  const inline = [];
  const beside = [];
  for (const figure of figures) {
    const script = [...figure.children].find(
      (child) => child.localName === "script" && child.hasAttribute("data-figure-spec"),
    );
    if (script) inline.push({ figure, script });
    else if (figure.hasAttribute(SPEC_SRC)) beside.push(figure);
  }
  if (!inline.length && !beside.length) return [];
  const plot = options.plot ?? (await loadPlot(options.wasm));
  const handles = [];
  for (const { figure, script } of inline) {
    let spec;
    try {
      spec = JSON.parse(script.textContent);
    } catch (error) {
      console.warn(`figure ${figure.getAttribute("data-figure")} stays static: ${error?.message ?? error}`);
      continue;
    }
    const handle = attach(figure, plot, spec);
    if (handle) handles.push(handle);
  }
  if (beside.length) observe(beside, plot, root.ownerDocument ?? root);
  return handles;
}
