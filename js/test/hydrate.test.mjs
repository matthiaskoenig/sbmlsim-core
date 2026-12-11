// `hydrateFigures` on a static report: every figure becomes interactive, a broken spec leaves its
// static SVG and warns once.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { test } from "node:test";

import { parseHTML } from "linkedom";

import { figureSpec, hydrateFigures } from "../hydrate.mjs";
import { ROOT, runtimeDir } from "./helpers.mjs";

const SPECS = path.join(ROOT, "crates", "plot", "tests", "specs");
const wasm = () => readFileSync(path.join(runtimeDir(), "plot.wasm"));
/**
 * How long a test waits for a page to hydrate. Only a page which never hydrates waits this long,
 * so it is no measure of how fast the machine is, only of how long such a failure takes to show.
 */
const PATIENCE_MS = 120_000;

const beside = (key, src) =>
  `<figure data-figure="${key}" data-figure-spec-src="${src}">` +
  `<svg class="sbmlsim-figure"><text>static ${key}</text></svg></figure>`;

const figure = (key, spec) =>
  `<figure data-figure="${key}"><svg class="sbmlsim-figure"><text>static ${key}</text></svg>` +
  `<script type="application/json" data-figure-spec="${key}">${spec.replaceAll("</", "<\\/")}</script></figure>`;

function report(...figures) {
  const { document, window } = parseHTML(`<!doctype html><html><head></head><body>${figures.join("")}</body></html>`);
  window.requestAnimationFrame = () => 0;
  window.requestIdleCallback = () => 0;
  return document;
}

test("hydrates_every_figure", async () => {
  const grid = readFileSync(path.join(SPECS, "grid.json"), "utf8");
  const bench = readFileSync(path.join(SPECS, "benchmark.json"), "utf8");
  const document = report(figure("a", grid), figure("b", bench));
  const handles = await hydrateFigures(document, { wasm: wasm() });
  assert.equal(handles.length, 2);
  for (const key of ["a", "b"]) {
    const svg = document.querySelector(`figure[data-figure="${key}"] svg`);
    assert.ok(svg.querySelector("[data-element]"), "the rendered figure replaced the static one");
    assert.ok(!svg.textContent.includes("static"));
    assert.ok(document.querySelector(`script[data-figure-spec="${key}"]`), "the spec stays");
  }
});

test("hydrates_a_figure_of_encoded_columns", async () => {
  // the columns as the base64 of their doubles (since 0.78.0) draw the figure of the arrays
  const encoded = readFileSync(path.join(SPECS, "f64_columns.json"), "utf8");
  const plain = readFileSync(path.join(SPECS, "every_kind.json"), "utf8");
  assert.match(encoded, /"f64"/);
  const document = report(figure("dense", encoded), figure("plain", plain));
  const handles = await hydrateFigures(document, { wasm: wasm() });
  assert.equal(handles.length, 2);
  const svg = (key) => document.querySelector(`figure[data-figure="${key}"] svg`);
  assert.ok(svg("dense").querySelector("[data-element]"), "the rendered figure replaced the static one");
  assert.equal(svg("dense").outerHTML.replaceAll("dense", "KEY"), svg("plain").outerHTML.replaceAll("plain", "KEY"));
});

test("broken_spec_keeps_static_svg", async () => {
  const grid = readFileSync(path.join(SPECS, "grid.json"), "utf8");
  const document = report(figure("good", grid), figure("bad", '{"contract": "figure/1"'), figure("worse", "{}"));
  const warnings = [];
  const original = console.warn;
  console.warn = (...args) => warnings.push(args.join(" "));
  let handles;
  try {
    handles = await hydrateFigures(document, { wasm: wasm() });
  } finally {
    console.warn = original;
  }
  assert.equal(handles.length, 1);
  assert.match(document.querySelector('figure[data-figure="bad"] svg').textContent, /static bad/);
  assert.match(document.querySelector('figure[data-figure="worse"] svg').textContent, /static worse/);
  assert.equal(warnings.filter((w) => w.includes("bad")).length, 1);
  assert.equal(warnings.length, 2);
});

test("a_page_without_figures_loads_nothing", async () => {
  assert.deepEqual(await hydrateFigures(report(), { wasm: undefined }), []);
});

test("a_second_call_attaches_nothing_again", async () => {
  const grid = readFileSync(path.join(SPECS, "grid.json"), "utf8");
  const document = report(figure("a", grid));
  const first = await hydrateFigures(document, { wasm: wasm() });
  assert.equal(first.length, 1);
  assert.equal(document.querySelector("figure").getAttribute("data-hydrated"), "");
  assert.deepEqual(await hydrateFigures(document, { wasm: wasm() }), []);
  assert.equal(document.querySelectorAll("figure > svg").length, 1);
});

test("the_generated_page_script_hydrates_a_report", async (t) => {
  const python = path.join(ROOT, ".venv", "bin", "python");
  let text;
  try {
    text = execFileSync(python, ["-c", "from sbmlsim_core import web; print(web.figure_script())"], {
      encoding: "utf8",
      maxBuffer: 1 << 28,
    });
  } catch {
    t.skip("the python package is not installed in .venv");
    return;
  }
  const grid = readFileSync(path.join(SPECS, "grid.json"), "utf8");
  const { document, window } = parseHTML(
    `<!doctype html><html><head></head><body>${figure("a", grid)}</body></html>`,
  );
  window.requestAnimationFrame = () => 0;
  window.requestIdleCallback = () => 0;
  window.atob = (data) => Buffer.from(data, "base64").toString("latin1");
  const context = vm.createContext(window);
  context.console = console;
  context.URL = URL;
  context.TextDecoder = TextDecoder;
  context.TextEncoder = TextEncoder;
  context.WebAssembly = WebAssembly;
  context.Uint8Array = Uint8Array;
  vm.runInContext(text, context);
  // the script compiles the renderer before it hydrates, which a busy machine can make take
  // long: the test waits for it
  const since = performance.now();
  while (!document.querySelector("figure[data-hydrated]") && performance.now() - since < PATIENCE_MS) {
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  const svg = document.querySelector("figure svg");
  assert.ok(document.querySelector("figure[data-hydrated]"));
  assert.ok(svg.querySelector("[data-element]"));
  assert.ok(!svg.textContent.includes("static"));
});

test("a_static_svg_inside_a_wrapper_is_replaced", async () => {
  const grid = readFileSync(path.join(SPECS, "grid.json"), "utf8");
  const html =
    `<figure data-figure="n"><div class="wrap"><svg class="sbmlsim-figure"><text>static n</text></svg></div>` +
    `<script type="application/json" data-figure-spec="n">${grid.replaceAll("</", "<\\/")}</script></figure>`;
  const document = report(html);
  const handles = await hydrateFigures(document, { wasm: wasm() });
  assert.equal(handles.length, 1);
  assert.ok(!document.querySelector("figure").textContent.includes("static n"), "the static SVG is gone");
  assert.ok(document.querySelector(".wrap svg [data-element]"), "the wrapped one was replaced");
});

test("a_spec_beside_the_page_attaches_its_figure", async () => {
  const grid = readFileSync(path.join(SPECS, "grid.json"), "utf8");
  const document = report(beside("a", "a.spec.js"));
  assert.deepEqual(await hydrateFigures(document, { wasm: wasm() }), []);
  const script = document.querySelector("script[src]");
  assert.equal(script.getAttribute("src"), "a.spec.js", "the script of the spec was injected");
  assert.ok(!document.querySelector("figure[data-hydrated]"), "the figure waits for its spec");
  const handle = figureSpec(script, JSON.parse(grid));
  assert.ok(handle, "the spec attached its figure");
  const svg = document.querySelector('figure[data-figure="a"] svg');
  assert.ok(svg.querySelector("[data-element]"), "the rendered figure replaced the static one");
  assert.ok(!svg.textContent.includes("static"));
  assert.ok(!document.querySelector("script[src]"), "the script of the spec is gone");
});

test("a_spec_which_does_not_load_keeps_the_static_svg", async () => {
  const document = report(beside("a", "a.spec.js"));
  await hydrateFigures(document, { wasm: wasm() });
  const script = document.querySelector("script[src]");
  const warnings = [];
  const original = console.warn;
  console.warn = (...args) => warnings.push(args.join(" "));
  try {
    script.dispatchEvent(new document.defaultView.Event("error"));
    assert.equal(figureSpec(script, { contract: "figure/1" }), null, "the figure is gone");
  } finally {
    console.warn = original;
  }
  assert.match(document.querySelector("figure svg").textContent, /static a/);
  assert.equal(warnings.length, 2);
  assert.match(warnings[0], /a.spec.js/);
});

test("an_inline_spec_wins_over_one_beside_the_page", async () => {
  const grid = readFileSync(path.join(SPECS, "grid.json"), "utf8");
  const html =
    `<figure data-figure="a" data-figure-spec-src="a.spec.js">` +
    `<svg class="sbmlsim-figure"><text>static a</text></svg>` +
    `<script type="application/json" data-figure-spec="a">${grid.replaceAll("</", "<\\/")}</script></figure>`;
  const document = report(html);
  const handles = await hydrateFigures(document, { wasm: wasm() });
  assert.equal(handles.length, 1);
  assert.ok(!document.querySelector("script[src]"), "nothing was loaded beside the page");
});

test("an_observer_loads_the_spec_of_a_figure_which_comes_into_view", async () => {
  const grid = readFileSync(path.join(SPECS, "grid.json"), "utf8");
  const document = report(beside("a", "a.spec.js"), beside("b", "b.spec.js"));
  const observed = [];
  globalThis.IntersectionObserver = class {
    constructor(callback, options) {
      this.callback = callback;
      this.options = options;
      observed.push(this);
    }
    observe(target) {
      (this.targets ??= []).push(target);
    }
    unobserve(target) {
      this.targets = this.targets.filter((node) => node !== target);
    }
  };
  try {
    await hydrateFigures(document, { wasm: wasm() });
    assert.equal(observed.length, 1);
    assert.equal(observed[0].targets.length, 2, "every figure beside the page is observed");
    assert.equal(observed[0].options.rootMargin, "600px");
    assert.equal(document.querySelectorAll("script[src]").length, 0, "nothing is loaded before it is near");
    const [first] = observed[0].targets;
    observed[0].callback([{ target: first, isIntersecting: true }]);
    assert.equal(observed[0].targets.length, 1, "the figure which came into view is not observed again");
    const script = document.querySelector("script[src]");
    assert.equal(script.getAttribute("src"), "a.spec.js");
    assert.ok(figureSpec(script, JSON.parse(grid)));
    assert.equal(document.querySelectorAll("figure[data-hydrated]").length, 1);
  } finally {
    delete globalThis.IntersectionObserver;
  }
});

test("a_spec_of_no_figure_warns", () => {
  const document = report();
  const warnings = [];
  const original = console.warn;
  console.warn = (...args) => warnings.push(args.join(" "));
  try {
    assert.equal(figureSpec(document.createElement("script"), {}), null);
    assert.equal(figureSpec(null, {}), null);
  } finally {
    console.warn = original;
  }
  assert.equal(warnings.length, 2);
});
