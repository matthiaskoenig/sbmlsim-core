// The state of the dashboard and what changes it: opening a problem (an example or an upload),
// fitting it, cancelling the fit. The components read the state and call the actions; the
// engine (the worker of the fit) comes in from outside, so a test drives the store with its own.

import { markRaw, reactive } from "vue";

import { exampleFiles, EXAMPLES } from "./core/examples.js";
import { problemFiles, readUpload } from "./core/files.js";
import { buildIndex } from "./core/links.js";
import { modelEntities } from "./core/sbml.js";
import { defaultSettings, fitRequest, openRequest, workersOf } from "./core/settings.js";

/** The views of the dashboard, in the order of its tabs. */
export const VIEWS = [
  { key: "problem", label: "Problem" },
  { key: "tables", label: "Tables" },
  { key: "fit", label: "Fit" },
  { key: "results", label: "Results" },
];

/** The ids of the models of a problem with their kind, from the SBML its YAML names. */
function entitiesOf(files, yaml, tables) {
  const entities = new Map();
  const base = yaml.includes("/") ? yaml.slice(0, yaml.lastIndexOf("/") + 1) : "";
  for (const model of Object.values(tables.yaml?.model_files ?? {})) {
    const text = files[`${base}${model.location}`] ?? files[model.location];
    if (typeof text !== "string") continue;
    for (const [id, entity] of modelEntities(text)) if (!entities.has(id)) entities.set(id, entity);
  }
  return entities;
}

/** Whether a problem opened with the options `a` is open with `b`; never for `a` of `null`, a
 * problem the engine lost. */
function sameOpen(a, b) {
  if (a === null) return false;
  return a.relativeTolerance === b.relativeTolerance && a.absoluteTolerance === b.absoluteTolerance && a.workers === b.workers;
}

/**
 * The store of a dashboard.
 *
 * @param {{engine: object, cores?: number}} options the engine of `engine.js` (or a test's)
 */
export function createStore({ engine, cores = 4 }) {
  const state = reactive({
    view: "problem",
    busy: null,
    stage: "",
    error: null,
    problem: null,
    settings: defaultSettings({ cores }),
    errors: {},
    fit: null,
    result: null,
    resultFigures: [],
  });

  /** Opens a problem from its files, closing the one before. */
  async function open({ files, yaml, title, source, example = null }) {
    if (state.busy) return false;
    const { options } = openRequest(state.settings);
    const workers = workersOf(state.settings);
    state.busy = "opening";
    state.error = null;
    state.stage = "Starting the engine";
    try {
      const opened = await engine.open({ files, yaml, workers, options }, { onStage: (text) => (state.stage = text) });
      const { summary } = opened;
      const entities = entitiesOf(files, yaml, summary.tables);
      state.problem = {
        title,
        source,
        example,
        yaml,
        yamlText: files[yaml],
        summary: markRaw(summary),
        entities: markRaw(entities),
        index: markRaw(buildIndex(summary.tables, entities)),
        workers: opened.workers,
        fallback: opened.fallback,
        openedWith: { ...options, workers },
        files: markRaw(files),
      };
      state.fit = null;
      state.result = null;
      state.resultFigures = [];
      return true;
    } catch (error) {
      // a worker which stopped lost the problem it had open: the next fit opens it again
      if (error.lost && state.problem) state.problem.openedWith = null;
      state.error = { title: "The problem could not be opened", message: error.message };
      return false;
    } finally {
      state.busy = null;
      state.stage = "";
    }
  }

  /** Opens an example of `examples/`. */
  async function openExample(id) {
    if (state.busy) return false;
    const example = EXAMPLES.find((entry) => entry.id === id);
    state.error = null;
    let files;
    try {
      files = await exampleFiles(id);
    } catch (error) {
      state.error = { title: "The example could not be loaded", message: error.message };
      return false;
    }
    return open({ files, yaml: example.yaml, title: example.title, source: "example", example });
  }

  /** Opens the files a reader chose or dropped: files, a folder or a zip. */
  async function openUpload(chosen) {
    if (state.busy) return false;
    state.error = null;
    let problem;
    try {
      problem = problemFiles(await readUpload(chosen));
    } catch (error) {
      state.error = { title: "The upload is no PEtab problem", message: error.message };
      return false;
    }
    const name = problem.yaml.replace(/\.ya?ml$/i, "");
    return open({ ...problem, title: name === "problem" ? "Uploaded problem" : name, source: "upload" });
  }

  /** The steps of a running fit: the cost of every start by iteration and the counters. */
  function takeSteps(steps) {
    const fit = state.fit;
    if (!fit) return;
    for (const step of steps) {
      const at = step.start;
      fit.simulations[at] = step.simulations;
      // the last step of a start which failed reports its infinite cost at iteration 0, which
      // is no cost of an iteration: its trace stays as it was
      const failed = step.done && !Number.isFinite(step.cost);
      if (step.cost !== null && step.iteration !== null && !failed) {
        const trace = fit.traces[at];
        // the objective, as the counters and the runs show it: the cost less the offset
        trace[step.iteration] = step.objective;
        trace.length = step.iteration + 1;
        fit.latest[at] = step.objective;
      }
      if (step.done) fit.done[at] = true;
      fit.seconds = step.seconds;
    }
    let best = null;
    for (const [k, objective] of fit.latest.entries()) {
      if (typeof objective === "number" && Number.isFinite(objective) && (best === null || objective < fit.latest[best])) best = k;
    }
    fit.best = best;
    fit.version += 1;
  }

  /** Fits the open problem with the settings, opening it again where its tolerances changed. */
  async function fit() {
    if (!state.problem || state.busy) return false;
    const request = fitRequest(state.settings);
    const opening = openRequest(state.settings);
    state.errors = { ...request.errors, ...opening.errors };
    if (Object.keys(state.errors).length > 0) return false;
    const workers = workersOf(state.settings);
    if (!sameOpen(state.problem.openedWith, { ...opening.options, workers })) {
      const { files, yaml, title, source, example } = state.problem;
      if (!(await open({ files, yaml, title, source, example }))) return false;
    }
    const starts = request.options.starts;
    state.fit = {
      starts,
      traces: markRaw(Array.from({ length: starts }, () => [])),
      latest: Array(starts).fill(null),
      simulations: Array(starts).fill(0),
      done: Array(starts).fill(false),
      best: null,
      seconds: 0,
      began: performance.now(),
      version: 0,
      cancelling: false,
      error: null,
    };
    state.result = null;
    state.resultFigures = [];
    state.busy = "fitting";
    state.error = null;
    try {
      const result = await engine.fit(request.options, {
        onSteps: takeSteps,
        onStage: (text) => (state.stage = text),
      });
      // the traces of the runs, exact where a step was not posted
      result.runs.forEach((run, k) => {
        state.fit.traces[k] = run.trace.map((cost) => cost - run.offset);
        // a run which a cancel or the time limit stopped did not finish
        state.fit.done[k] = run.status !== "UserRequested";
      });
      state.fit.best = result.best.index;
      state.fit.seconds = result.seconds;
      state.fit.version += 1;
      state.result = markRaw(result);
      return true;
    } catch (error) {
      // a worker which stopped lost the problem: the next fit opens it again
      if (error.lost && state.problem) state.problem.openedWith = null;
      state.fit.error = error.message;
      state.error = { title: "The fit failed", message: error.message };
      return false;
    } finally {
      state.busy = null;
      state.stage = "";
    }
  }

  function cancel() {
    if (state.busy !== "fitting" || !state.fit) return;
    state.fit.cancelling = true;
    engine.cancel();
  }

  function dismissError() {
    state.error = null;
  }

  return { state, openExample, openUpload, fit, cancel, dismissError, takeSteps };
}
