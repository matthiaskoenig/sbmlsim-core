// The end-to-end check of the dashboard in a real browser: the built app (`npm run build`) served
// from a sub-path, driven in headless Chrome over the DevTools protocol. It opens Boehm on its
// page of the overview and the tables, filters them by a search and clears it, fits it from two
// starts, checks that the results show the eight plots of the fit report in their
// groups and its noise parameters marked with a row per error group, expands a plot to the full
// window and closes it with Escape, downloads a plot as SVG and as PNG, and draws the report in
// the dark theme and on a narrow screen, the texts of the costs and the parameters inside their
// panels; there it analyses the best fit: the Fisher information
// with its correlations, the profiles of two parameters, the Sobol indices of a small design and
// the elementary effects of Morris. Then it opens the estimated error model of midazolam from the
// page which opens a problem, whose noise parameters show their kind and group in its parameter
// table, and fits it, its residuals drawn per error group,
// with no error or warning in the console.
//
//   npm run build && npm run check:browser
//   node scripts/browser-check.mjs --chrome /usr/bin/chromium --dist dist
//
// Chrome is `--chrome`, `$CHROME` or the first of google-chrome, chromium and chromium-browser on
// the path. No dependency: Node's `WebSocket` speaks the protocol.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const APP = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function option(name) {
  const k = process.argv.indexOf(name);
  return k < 0 ? undefined : process.argv[k + 1];
}

const DIST = path.resolve(option("--dist") ?? process.env.PETAB_DASHBOARD_OUT ?? path.join(APP, "dist"));
/** The sub-path the app is served under, as the docs serve it. */
const BASE = "/sbmlsim-core/petab_app/";
const TIMEOUT = 180_000;

/** The plots whose SVG is drawn at another width than the one it is shown at, scaled by the page. */
const DRAWN_SCALED = `[...document.querySelectorAll(".plot")].filter((p) => { const svg = p.querySelector("svg.sbmlsim-figure"); return !svg || Math.abs(Number(svg.getAttribute("width")) - svg.getBoundingClientRect().width) > 1; }).map((p) => p.dataset.plot)`;

/** The texts of the panels of the costs and the parameters which reach out of their panel, which
 * cuts them off (its clip, in the space of the group it clips): the builders place them for the
 * width the plot is drawn at. */
const TEXTS_CUT = `[...document.querySelectorAll("[data-plot=cost] svg.sbmlsim-figure, [data-plot=parameters] svg.sbmlsim-figure")].flatMap((svg) => [...svg.querySelectorAll(".sbmlsim-text text")].filter((t) => { const clipped = t.closest("[clip-path]"); const clip = clipped?.getAttribute("clip-path").match(/#([^)]+)/)?.[1]; const rect = clip && svg.getElementById(clip)?.querySelector("rect"); if (!rect) return false; const [x, width] = [Number(rect.getAttribute("x")), Number(rect.getAttribute("width"))]; const box = t.getBBox(); const m = clipped.getScreenCTM().inverse().multiply(t.getScreenCTM()); const left = m.a * box.x + m.e; return left < x - 0.5 || left + m.a * box.width > x + width + 0.5; }).map((t) => t.textContent))`;

/** The plots whose SVG is drawn narrower than it is shown, its text scaled up. */
const DRAWN_NARROWER = `[...document.querySelectorAll(".plot")].filter((p) => { const svg = p.querySelector("svg.sbmlsim-figure"); return !svg || Number(svg.getAttribute("width")) < svg.getBoundingClientRect().width - 1; }).map((p) => p.dataset.plot)`;

function chrome() {
  const given = option("--chrome") ?? process.env.CHROME;
  if (given) return given;
  for (const name of ["google-chrome", "chromium", "chromium-browser"]) {
    for (const dir of (process.env.PATH ?? "").split(path.delimiter)) {
      if (existsSync(path.join(dir, name))) return path.join(dir, name);
    }
  }
  throw new Error("no Chrome: give --chrome or $CHROME");
}

const TYPES = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".mjs": "text/javascript",
  ".css": "text/css",
  ".wasm": "application/wasm",
  ".json": "application/json",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".ico": "image/x-icon",
  ".woff2": "font/woff2",
  ".txt": "text/plain",
  ".tsv": "text/tab-separated-values",
  ".yaml": "text/yaml",
  ".xml": "application/xml",
};

/** A static server of the build under `BASE`. */
function serve() {
  const server = createServer((request, response) => {
    const url = new URL(request.url, "http://localhost");
    let file = url.pathname.startsWith(BASE) ? path.join(DIST, decodeURIComponent(url.pathname.slice(BASE.length))) : null;
    if (file && !file.startsWith(DIST)) file = null;
    if (file && existsSync(file) && statSync(file).isDirectory()) file = path.join(file, "index.html");
    if (!file || !existsSync(file)) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, { "content-type": TYPES[path.extname(file)] ?? "application/octet-stream" });
    response.end(readFileSync(file));
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server)));
}

/** Chrome, headless, and the URL of its DevTools. */
function launch(profile) {
  const child = spawn(
    chrome(),
    [
      "--headless=new",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--window-size=1440,1000",
      // a runner of CI restricts the user namespaces the sandbox of Chrome needs; it loads this app only
      ...(process.env.CI ? ["--no-sandbox"] : []),
      "about:blank",
    ],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  return new Promise((resolve, reject) => {
    let text = "";
    const timer = setTimeout(() => {
      child.kill("SIGKILL");
      reject(new Error(`Chrome did not start:\n${text}`));
    }, 30_000);
    child.on("error", (error) => {
      clearTimeout(timer);
      reject(new Error(`Chrome did not start: ${error.message}`));
    });
    child.stderr.on("data", (chunk) => {
      text += chunk;
      const found = /DevTools listening on (ws:\/\/\S+)/.exec(text);
      if (found) {
        clearTimeout(timer);
        resolve({ child, endpoint: found[1] });
      }
    });
    child.on("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`Chrome stopped (${code}):\n${text}`));
    });
  });
}

/**
 * Chrome of `launch`, started a second time when the first does not listen in time: a runner of
 * CI now and then keeps a fresh Chrome from starting for longer than that. Every try has a
 * profile of its own, which `profiles` collects for their removal at the end.
 */
async function start(profiles) {
  for (let attempt = 1; ; attempt += 1) {
    const profile = mkdtempSync(path.join(tmpdir(), "petab-dashboard-chrome-"));
    profiles.push(profile);
    try {
      return await launch(profile);
    } catch (error) {
      if (attempt === 2) throw error;
      console.error(`browser-check: ${error.message.split("\n")[0]}, starting it once more`);
    }
  }
}

/** A session of the DevTools protocol over a WebSocket: `send(method, params)` and `on(method, f)`. */
async function connect(url) {
  const socket = new WebSocket(url);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error(`no connection to ${url}`));
  });
  let id = 0;
  const pending = new Map();
  const listeners = new Map();
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id !== undefined) {
      const { resolve, reject } = pending.get(message.id);
      pending.delete(message.id);
      if (message.error) reject(new Error(`${message.error.message} ${message.error.data ?? ""}`));
      else resolve(message.result);
    } else {
      for (const listener of listeners.get(message.method) ?? []) listener(message.params);
    }
  };
  return {
    send(method, params = {}) {
      id += 1;
      socket.send(JSON.stringify({ id, method, params }));
      return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
    },
    on(method, listener) {
      listeners.set(method, [...(listeners.get(method) ?? []), listener]);
    },
    close: () => socket.close(),
  };
}

const steps = [];
/** The errors and warnings of the console, which a failure reports as well. */
const problems = [];
function step(text) {
  steps.push(text);
  console.log(`browser-check: ${text}`);
}

async function main() {
  if (!existsSync(path.join(DIST, "index.html"))) throw new Error(`${DIST} has no build: run 'npm run build'`);
  const server = await serve();
  const origin = `http://127.0.0.1:${server.address().port}`;
  const profiles = [];
  const downloads = mkdtempSync(path.join(tmpdir(), "petab-dashboard-downloads-"));
  const { child, endpoint } = await start(profiles);
  let page = null;
  try {
    const browser = await connect(endpoint);
    const { targetId } = await browser.send("Target.createTarget", { url: "about:blank" });
    const debuggerHost = new URL(endpoint).host;
    page = await connect(`ws://${debuggerHost}/devtools/page/${targetId}`);
    page.on("Runtime.consoleAPICalled", ({ type, args }) => {
      if (type === "error" || type === "warning" || type === "assert") problems.push(`console.${type}: ${args.map((a) => a.value ?? a.description).join(" ")}`);
    });
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => problems.push(`exception: ${exceptionDetails.exception?.description ?? exceptionDetails.text}`));
    page.on("Log.entryAdded", ({ entry }) => {
      if (entry.level === "error") problems.push(`log: ${entry.text} ${entry.url ?? ""}`);
    });
    await Promise.all([page.send("Runtime.enable"), page.send("Log.enable"), page.send("Page.enable")]);
    await browser.send("Browser.setDownloadBehavior", { behavior: "allowAndName", downloadPath: downloads, eventsEnabled: true });
    const done = new Map();
    browser.on("Browser.downloadWillBegin", ({ guid, suggestedFilename }) => done.set(guid, { name: suggestedFilename, state: "started" }));
    browser.on("Browser.downloadProgress", ({ guid, state }) => {
      if (done.has(guid)) done.get(guid).state = state;
    });

    /** The value of an expression of the page, awaited; a thrown error fails the check. */
    async function evaluate(expression) {
      const { result, exceptionDetails } = await page.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true, timeout: TIMEOUT });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    }
    /** Waits until an expression of the page is truthy, and gives its value. */
    async function until(expression, what) {
      const began = Date.now();
      while (Date.now() - began < TIMEOUT) {
        const value = await evaluate(`(() => { try { return ${expression}; } catch { return null; } })()`);
        if (value) return value;
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
      throw new Error(`timed out waiting for ${what}`);
    }
    const click = (selector) => evaluate(`(() => { const e = ${selector}; if (!e) throw new Error("nothing to click: ${selector.replaceAll('"', "'")}"); e.click(); return true; })()`);
    const button = (text, within = "document") => `[...${within}.querySelectorAll("button")].find((b) => b.textContent.trim() === ${JSON.stringify(text)})`;

    await page.send("Page.navigate", { url: `${origin}${BASE}` });
    await until(`${button("Open")}`, "the examples");
    step("the app loads under a sub-path");

    await click(button("Open"));
    await until(`[...document.querySelectorAll("[role=tab]")].find((t) => t.textContent.includes("Fit") && !t.disabled)`, "the problem to open");
    // the page of the problem: its overview and its tables, and a search over both
    await until(`document.querySelector(".facts .stats") && document.querySelectorAll(".explorer tbody tr").length === 48 && location.search === "?example=Boehm_JProteomeRes2014"`, "the overview and the tables of Boehm");
    await evaluate(`(() => { const input = document.querySelector("input[name=search]"); input.value = "pSTAT5A_rel"; input.dispatchEvent(new Event("input")); return true; })()`);
    await until(`document.querySelectorAll(".explorer tbody tr").length === 16 && document.querySelector(".search-summary").textContent.trim().startsWith("18 rows in 3 tables") && document.querySelector(".explorer tbody mark")`, "the rows of the search");
    await click(`document.querySelector("button.clear")`);
    await until(`document.querySelectorAll(".explorer tbody tr").length === 48 && !document.querySelector("mark")`, "the tables without the search");
    step("Boehm opens on its overview and tables, which one search filters");
    await click(`[...document.querySelectorAll("[role=tab]")].find((t) => t.textContent.includes("Fit"))`);
    await until(`document.querySelector("input[name=starts]")`, "the settings");
    await evaluate(`(() => { const input = document.querySelector("input[name=starts]"); input.value = "2"; input.dispatchEvent(new Event("input")); document.querySelector("form").requestSubmit(); return true; })()`);
    await until(`${button("See the results")}`, "the fit");
    step("Boehm opens and fits from two starts");

    await click(`[...document.querySelectorAll("button")].find((b) => b.textContent.includes("See the results"))`);
    const groups = await until(
      `document.querySelectorAll(".plot svg.sbmlsim-figure").length === 8 && [...document.querySelectorAll(".report-group h2")].map((h) => h.textContent)`,
      "the eight plots of the fit report",
    );
    if (groups.join("|") !== "Optimization|Fit quality|Parameters and observables") throw new Error(`the groups are ${groups.join(", ")}`);
    // every plot is drawn at the width of its card, not scaled to it, so its text keeps its size
    const scaled = await evaluate(DRAWN_SCALED);
    if (scaled.length > 0) throw new Error(`plots scaled to their card: ${scaled.join(", ")}`);
    step("the results show the eight plots in Optimization, Fit quality and Parameters and observables");

    // the sd of every observable is a noise parameter: marked, and an error group of its own
    const noise = await evaluate(
      `(() => ({ marked: [...document.querySelectorAll(".results .badge.noise")].map((b) => b.closest(".parameter-id").querySelector(".mono").textContent), groups: [...document.querySelectorAll(".results section.card")].find((c) => c.querySelector("h2")?.textContent === "Noise")?.querySelectorAll("tbody tr").length ?? 0 }))()`,
    );
    const sds = ["log10_sd_pSTAT5A_rel", "log10_sd_pSTAT5B_rel", "log10_sd_rSTAT5A_rel"];
    if (noise.marked.join("|") !== sds.join("|")) throw new Error(`the noise parameters marked are ${noise.marked.join(", ")}`);
    if (noise.groups !== 3) throw new Error(`the noise has ${noise.groups} error groups, not 3`);
    step("the results mark the three noise parameters, each an error group of the noise");

    await click(`document.querySelector("[data-plot=goodness] button[aria-label^=Expand]")`);
    await until(`document.querySelector("dialog.expanded-plot[open] svg.sbmlsim-figure")`, "the expanded plot");
    const fills = await evaluate(
      `(() => { const svg = document.querySelector("dialog.expanded-plot svg.sbmlsim-figure"); const body = document.querySelector("dialog.expanded-plot .expanded-body").getBoundingClientRect(); const drawn = svg.getBoundingClientRect(); return { width: drawn.width, drawn: Number(svg.getAttribute("width")), height: drawn.height, body: body.height, window: innerWidth }; })()`,
    );
    if (fills.width < fills.window * 0.8) throw new Error(`the expanded plot is ${fills.width} of ${fills.window} pixels wide`);
    if (Math.abs(fills.drawn - fills.width) > 1) throw new Error(`the expanded plot is drawn ${fills.drawn} pixels wide and scaled to ${fills.width}`);
    if (fills.height > fills.body + 1) throw new Error(`the expanded plot is ${fills.height} pixels high in a window of ${fills.body}`);
    await page.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await page.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await until(`!document.querySelector("dialog.expanded-plot[open]")`, "Escape to close the expanded plot");
    step("a plot expands to the full window and Escape closes it");

    await click(`document.querySelector("[data-plot=waterfall] button[title$='as SVG']")`);
    await click(`document.querySelector("[data-plot=waterfall] button[title$='as PNG']")`);
    const began = Date.now();
    while ([...done.values()].filter(({ state }) => state === "completed").length < 2) {
      if (Date.now() - began > 30_000) throw new Error(`the downloads did not complete: ${JSON.stringify([...done.values()])}`);
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    const names = [...done.values()].map(({ name }) => name).sort();
    if (names.join("|") !== "Boehm_2014_STAT5_dimerization-waterfall.png|Boehm_2014_STAT5_dimerization-waterfall.svg") {
      throw new Error(`the downloads are ${names.join(", ")}`);
    }
    const files = readdirSync(downloads).map((name) => readFileSync(path.join(downloads, name)));
    const svg = files.find((bytes) => bytes.subarray(0, 4).toString() === "<svg");
    const png = files.find((bytes) => bytes.subarray(1, 4).toString() === "PNG");
    if (!svg || !svg.toString().includes("Waterfall")) throw new Error("the SVG download is no SVG of the waterfall");
    const [width, height] = ["width", "height"].map((name) => Number(new RegExp(`<svg[^>]* ${name}="([\\d.]+)"`).exec(svg.toString())[1]));
    const size = png && [png.readUInt32BE(16), png.readUInt32BE(20)];
    if (!size || size[0] !== Math.ceil(2 * width) || size[1] !== Math.ceil(2 * height)) {
      throw new Error(`the PNG download is ${size?.join(" by ")} pixels, not twice the ${width} by ${height} of the SVG`);
    }
    step("a plot downloads as SVG and as a PNG of twice its pixels");

    await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
    await until(`document.documentElement.dataset.theme === "dark"`, "the dark theme");
    // the plots draw again in the colours of the dark page: no black mark is left on it
    await until(
      `document.querySelectorAll(".plot svg.sbmlsim-figure").length === 8 && document.querySelectorAll(".plot svg.sbmlsim-figure [fill='#000000'], .plot svg.sbmlsim-figure [stroke='#000000']").length === 0`,
      "the plots in the dark theme",
    );
    step("the plots draw in the colours of the dark theme");

    await page.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    // on a narrow screen a plot is drawn at the width of its card or wider, which it scales down,
    // never narrower and scaled up, and a grid of panels flows into one column at the width of its
    // card; the page does not scroll sideways, and the texts of the costs and the parameters are
    // inside their panels
    await until(
      `(${DRAWN_NARROWER}).length === 0 && (${DRAWN_SCALED}).every((key) => !["goodness", "bland-altman", "observables"].includes(key)) && document.documentElement.scrollWidth <= 390 && (${TEXTS_CUT}).length === 0`,
      "the plots at the width of a narrow screen",
    );
    step("the plots fit a narrow screen");

    // the analyses at the best fit, on the narrow screen in the dark theme
    const tab = (key) => click(`document.getElementById("tab-${key}")`);
    // no black and no ink of the light theme, such as the error bars of bars, on the dark page
    const fitsNarrow = `document.documentElement.scrollWidth <= 390 && document.querySelectorAll(".plot svg.sbmlsim-figure [fill='#000000'], .plot svg.sbmlsim-figure [stroke='#000000']").length === 0
      && [...document.querySelectorAll(".plot svg.sbmlsim-figure .sbmlsim-element path")].every((path) => getComputedStyle(path).stroke !== "rgb(27, 31, 36)")`;
    await tab("identifiability");
    await until(`document.querySelector("[data-plot=correlation] svg.sbmlsim-figure")`, "the correlations of the Fisher information");
    const point = await evaluate(`document.querySelector(".point").textContent`);
    if (!point.includes("best fit")) throw new Error(`the analyses are not at the best fit: ${point}`);
    const fisherRows = await evaluate(`document.querySelectorAll("[aria-labelledby=fisher-title] tbody tr").length`);
    if (fisherRows !== 9) throw new Error(`the Fisher information has ${fisherRows} rows, not 9`);
    step("the identifiability shows the Fisher information and the correlations at the best fit");

    await click(button("None"));
    await until(`[...document.querySelectorAll("input[name=profileParameters]")].every((box) => !box.checked)`, "no parameter chosen");
    for (const id of ["log10_k_phos", "log10_sd_pSTAT5A_rel"]) {
      await click(`document.querySelector("input[name=profileParameters][value=${id}]")`);
      await until(`document.querySelector("input[name=profileParameters][value=${id}]").checked`, `${id} chosen`);
    }
    await evaluate(`(() => { const input = document.querySelector("input[name=maxPoints]"); input.value = "6"; input.dispatchEvent(new Event("input")); return true; })()`);
    await click(button("Profile"));
    await until(`document.querySelectorAll(".profile-result tbody tr").length === 2 && document.querySelector("[data-plot=profiles] svg.sbmlsim-figure")`, "the profiles of two parameters");
    await until(fitsNarrow, "the profiles at the width of a narrow screen in the dark theme");
    step("the profiles of two parameters draw with their intervals");

    await tab("sensitivity");
    await until(`document.querySelector("input[name=samples]")`, "the form of the sensitivity");
    await evaluate(`(() => { const input = document.querySelector("input[name=samples]"); input.value = "16"; input.dispatchEvent(new Event("input")); return true; })()`);
    await click(button("Analyse"));
    await until(`document.querySelector("[data-plot=sensitivity] svg.sbmlsim-figure")`, "the Sobol indices");
    // 16 base samples of Saltelli's design of 9 parameters: 16 × (9 + 2) points
    const counters = await evaluate(`Object.fromEntries([...document.querySelectorAll(".counters div")].map((d) => [d.querySelector("dt").textContent, d.querySelector("dd").textContent.trim()]))`);
    if (counters.Points !== "176 / 176" || counters.Failed !== "0") throw new Error(`the counters of the sensitivity are ${JSON.stringify(counters)}`);
    await until(fitsNarrow, "the Sobol indices at the width of a narrow screen in the dark theme");
    step("the Sobol indices of a small design draw with their failed points");

    await evaluate(`(() => { const select = document.querySelector("select[name=method]"); select.value = "morris"; select.dispatchEvent(new Event("change")); return true; })()`);
    await until(`document.querySelector("input[name=samples]").placeholder === "64"`, "the trajectories of Morris");
    await evaluate(`(() => { const input = document.querySelector("input[name=samples]"); input.value = "4"; input.dispatchEvent(new Event("input")); return true; })()`);
    await click(button("Analyse"));
    // 4 trajectories of 9 parameters: 4 × (9 + 1) points, the effects on the objective as a plot and a table
    await until(
      `document.querySelector(".counters dd")?.textContent.trim() === "40 / 40" && document.querySelector("[data-plot=sensitivity] svg.sbmlsim-figure [data-legend=mu_star]") && document.querySelectorAll(".sensitivity-result table tbody tr").length === 9`,
      "the elementary effects of Morris",
    );
    await until(fitsNarrow, "the elementary effects at the width of a narrow screen in the dark theme");
    step("the elementary effects of Morris draw as a plot above their table");

    await click(`[...document.querySelectorAll(".top-actions button")].find((b) => b.textContent.includes("Open another"))`);
    await until(`[...document.querySelectorAll("h3")].find((h) => h.textContent.includes("estimated error model"))`, "the examples");
    await click(`[...document.querySelectorAll("h3")].find((h) => h.textContent.includes("estimated error model")).closest(".example").querySelector("button")`);
    await until(`[...document.querySelectorAll(".table-tab")].find((t) => t.textContent.startsWith("Parameters"))`, "the tables of the error model");
    await click(`[...document.querySelectorAll(".table-tab")].find((t) => t.textContent.startsWith("Parameters"))`);
    await until(`[...document.querySelectorAll(".cell-detail")].map((d) => d.textContent).join("|") === "log · Cveplasma_mid|log · Cveplasma_mid1oh"`, "the noise parameters of the error model with their kind and group");
    await click(`[...document.querySelectorAll("[role=tab]")].find((t) => t.textContent.trim() === "Fit")`);
    await until(`document.querySelector("input[name=starts]")`, "the settings");
    await evaluate(`(() => { const input = document.querySelector("input[name=starts]"); input.value = "2"; input.dispatchEvent(new Event("input")); document.querySelector("form").requestSubmit(); return true; })()`);
    await until(`${button("See the results")}`, "the fit of the error model");
    await click(`[...document.querySelectorAll("button")].find((b) => b.textContent.includes("See the results"))`);
    await until(
      `document.querySelector("[data-plot=noise-residuals] svg.sbmlsim-figure") && [...document.querySelectorAll(".results section.card")].find((c) => c.querySelector("h2")?.textContent === "Noise")?.querySelectorAll("tbody tr").length === 2`,
      "the noise of two error groups and their residuals",
    );
    await until(`${fitsNarrow} && (${TEXTS_CUT}).length === 0`, "the error model at the width of a narrow screen in the dark theme");
    step("the error model of midazolam shows its kind and groups, and its residuals per error group");

    if (problems.length > 0) throw new Error(`the console has errors:\n${problems.join("\n")}`);
    step("no error or warning in the console");
    browser.close();
  } finally {
    page?.close();
    // the profile is removed once Chrome stopped writing it, which a crashed Chrome did already
    if (child.exitCode === null && child.signalCode === null) {
      const stopped = new Promise((resolve) => child.once("exit", resolve));
      child.kill();
      const forced = setTimeout(() => child.kill("SIGKILL"), 5000);
      await stopped;
      clearTimeout(forced);
    }
    server.close();
    // the helpers of Chrome may still write the profile for a moment after Chrome exited,
    // which a single removal meets as ENOTEMPTY
    const removal = { recursive: true, force: true, maxRetries: 10, retryDelay: 200 };
    for (const profile of profiles) rmSync(profile, removal);
    rmSync(downloads, removal);
  }
}

main().then(
  () => console.log(`browser-check: passed (${steps.length} steps)`),
  (error) => {
    console.error(`browser-check: FAILED after ${steps.length} steps: ${error.message}`);
    if (problems.length > 0) console.error(`browser-check: the console:\n${problems.join("\n")}`);
    process.exit(1);
  },
);
