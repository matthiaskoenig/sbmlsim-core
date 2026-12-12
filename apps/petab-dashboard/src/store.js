// The state of the dashboard and what changes it: opening a problem (an example, a problem of the
// PEtab benchmark collection or an upload),
// fitting it, analysing it (the Fisher information and the profiles at a point, the global
// sensitivity over the bounds), cancelling what runs. The components read the state and call the
// actions; the engine (the worker of the fit) comes in from outside, so a test drives the store
// with its own.

import { computed, markRaw, reactive } from "vue";

import {
  analysisPoint,
  createProfileProgress,
  defaultAnalysisSettings,
  MAX_POINTS,
  profileFraction,
  profileRequest,
  sensitivityRequest,
  takeProfilePoints,
} from "./core/analyses.js";

import { BENCHMARK, benchmarkFiles } from "./core/benchmark.js";
import { exampleDocuments, exampleFiles, EXAMPLES } from "./core/examples.js";
import { problemFiles, readUpload } from "./core/files.js";
import { buildIndex } from "./core/links.js";
import { noiseParameters } from "./core/noise.js";
import { modelEntities } from "./core/sbml.js";
import { defaultSettings, fitRequest, openRequest, workersOf } from "./core/settings.js";

/** The views of the dashboard, in the order of its tabs: the problem is its overview and its
 * tables. The page which opens a problem, `"open"`, has no tab of its own. */
export const VIEWS = [
  { key: "problem", label: "Problem" },
  { key: "fit", label: "Fit" },
  { key: "results", label: "Results" },
  { key: "identifiability", label: "Identifiability" },
  { key: "sensitivity", label: "Sensitivity" },
];

/** The analyses of a problem, none run yet. */
const noAnalyses = () => ({ fisher: null, profile: null, sensitivity: null });

/**
 * The query of the link to a problem, `?example=<id>` or `?benchmark=<id>`; none for an upload,
 * which only the machine of its reader has.
 */
export function problemLink(problem) {
  if (problem?.source === "example") return `?example=${encodeURIComponent(problem.example.id)}`;
  if (problem?.source === "benchmark") return `?benchmark=${encodeURIComponent(problem.benchmark.id)}`;
  return "";
}

/** The problem a query links to: `{ kind: "example"|"benchmark", id }`, `null` for none. */
export function linkedProblem(search) {
  const query = new URLSearchParams(search);
  for (const kind of ["example", "benchmark"]) {
    const id = query.get(kind);
    if (id) return { kind, id };
  }
  return null;
}

/** Whether an error of the engine is the abort of a cancel. */
const aborted = (error) => error?.name === "AbortError";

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

/** Whether the options `a` and `b` simulate alike: the same tolerances of the integrator. */
function sameTolerances(a, b) {
  return a.relativeTolerance === b.relativeTolerance && a.absoluteTolerance === b.absoluteTolerance;
}

/** Whether a problem opened with the options `a` is open with `b`; never for `a` of `null`, a
 * problem the engine lost. */
function sameOpen(a, b) {
  if (a === null) return false;
  return sameTolerances(a, b) && a.workers === b.workers;
}

/**
 * The store of a dashboard.
 *
 * @param {{engine: object, cores?: number, fetch?: typeof fetch, base?: string}} options the engine of
 *   `engine.js` (or a test's), the cores of the machine, the fetch the problems of the benchmark
 *   collection are downloaded with and the URL the page is served from
 */
export function createStore({ engine, cores = 4, fetch: download = (...args) => globalThis.fetch(...args), base = "./" }) {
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
    analysisSettings: null,
    analysisErrors: {},
    analyses: noAnalyses(),
  });

  /** The point the identifiability reads: the best fit, else the nominal values. */
  const point = computed(() => (state.problem ? analysisPoint({ summary: state.problem.summary, result: state.result }) : null));

  /**
   * Opens a problem from its files, closing the one before, with the settings of the fit or the
   * options `as` it was opened with before. `again` opens the problem which is open again: its fit
   * and its analyses stay, but the analyses of other tolerances of the integrator. `hold` keeps
   * the engine busy after a problem opened, for the action which opened it.
   */
  async function open(
    { files, yaml, title, source, example = null, benchmark = null, readme = null, license = null, reference = null },
    { again = false, as = null, hold = false } = {},
  ) {
    if (state.busy) return false;
    const options = as ? { relativeTolerance: as.relativeTolerance, absoluteTolerance: as.absoluteTolerance } : openRequest(state.settings).options;
    const workers = as ? as.workers : workersOf(state.settings);
    const previous = state.problem;
    let opened = false;
    state.busy = "opening";
    state.error = null;
    state.stage = "Starting the engine";
    try {
      const answer = await engine.open({ files, yaml, workers, options }, { onStage: (text) => (state.stage = text) });
      const { summary } = answer;
      const entities = entitiesOf(files, yaml, summary.tables);
      state.problem = {
        title,
        source,
        example,
        benchmark,
        // what the page tells about the problem beside its tables: its README and its license as
        // texts, and the log-likelihood the results compare a fit with
        readme,
        license,
        reference,
        yaml,
        yamlText: files[yaml],
        summary: markRaw(summary),
        entities: markRaw(entities),
        index: markRaw(buildIndex(summary.tables, entities)),
        // the parameters of the noise, which the views mark where they list parameters
        noise: markRaw(noiseParameters(summary.tables, entities)),
        workers: answer.workers,
        fallback: answer.fallback,
        // the options the engine has the problem open with, `null` once it lost it, and the
        // ones it was opened with, which stay
        openedWith: { ...options, workers },
        openedAs: { ...options, workers },
        files: markRaw(files),
      };
      if (!again) {
        state.view = "problem";
        state.fit = null;
        state.result = null;
        state.analysisSettings = defaultAnalysisSettings(summary);
        state.analysisErrors = {};
        state.analyses = noAnalyses();
      } else if (!sameTolerances(previous.openedAs, options)) {
        // the analyses simulated with other tolerances
        state.analyses = noAnalyses();
      }
      opened = true;
      return true;
    } catch (error) {
      // a worker which stopped lost the problem it had open: the next action opens it again
      if (error.lost && state.problem) state.problem.openedWith = null;
      state.error = { title: "The problem could not be opened", message: error.message };
      return false;
    } finally {
      if (!(hold && opened)) state.busy = null;
      state.stage = "";
    }
  }

  /** Opens an example of `examples/`. */
  async function openExample(id) {
    if (state.busy) return false;
    const example = EXAMPLES.find((entry) => entry.id === id);
    state.error = null;
    if (!example) {
      state.error = { title: "The example could not be loaded", message: `there is no example ${id}` };
      return false;
    }
    let files;
    let documents;
    try {
      [files, documents] = await Promise.all([exampleFiles(id), exampleDocuments(id)]);
    } catch (error) {
      state.error = { title: "The example could not be loaded", message: error.message };
      return false;
    }
    return open({ files, yaml: example.yaml, title: example.title, source: "example", example, ...documents, reference: example.reference });
  }

  /**
   * Opens a problem of the PEtab benchmark collection, its files downloaded (from GitHub, or from
   * the conversions beside the page) while the page says how far.
   */
  async function openBenchmark(id) {
    if (state.busy) return false;
    const benchmark = BENCHMARK.find((entry) => entry.id === id);
    state.error = null;
    if (!benchmark) {
      state.error = { title: "The benchmark problem could not be loaded", message: `the collection has no problem ${id}` };
      return false;
    }
    const where = benchmark.encoding === "collection" ? "GitHub" : "this site";
    state.busy = "opening";
    state.stage = `Downloading ${id} from ${where}`;
    let files;
    try {
      files = await benchmarkFiles(benchmark, {
        fetch: download,
        base,
        onProgress: (done, total) => (state.stage = `Downloading ${id} from ${where}: ${done} of ${total} files`),
      });
    } catch (error) {
      state.error = { title: "The benchmark problem could not be loaded", message: error.message };
      return false;
    } finally {
      state.busy = null;
      state.stage = "";
    }
    return open({ files, yaml: "problem.yaml", title: id, source: "benchmark", benchmark, reference: benchmark.reference });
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

  /** Opens the problem of a link (`linkedProblem`). */
  async function openLinked(link) {
    if (link?.kind === "example") return openExample(link.id);
    if (link?.kind === "benchmark") return openBenchmark(link.id);
    return false;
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
    // the engine stays busy from the opening to the fit, so no other action starts between
    if (!sameOpen(state.problem.openedWith, { ...opening.options, workers }) && !(await open(state.problem, { again: true, hold: true }))) {
      return false;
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
    // the analyses at the point of the fit before are of a point which is gone
    state.analyses.fisher = null;
    state.analyses.profile = null;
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

  /**
   * Runs an analysis on the engine as `busy`: the entry of `state.analyses` is made running,
   * then done with the value, stopped by a cancel, or failed with the refusal of the engine.
   */
  async function analyse(key, entry, run) {
    // a problem the engine lost (its worker stopped) opens again as it was, its analyses kept
    if (state.problem.openedWith === null && !(await open(state.problem, { again: true, as: state.problem.openedAs, hold: true }))) {
      return false;
    }
    state.analyses[key] = { status: "running", value: null, error: null, cancelling: false, began: performance.now(), seconds: null, ...entry };
    const current = state.analyses[key];
    state.busy = key;
    state.error = null;
    try {
      const value = await run(current);
      current.value = markRaw(value);
      current.status = "done";
      return true;
    } catch (error) {
      // a worker which stopped lost the problem: the next action opens it again
      if (error.lost && state.problem) state.problem.openedWith = null;
      if (aborted(error)) current.status = "stopped";
      else {
        current.status = "failed";
        current.error = error.message;
      }
      return false;
    } finally {
      current.cancelling = false;
      current.seconds = (performance.now() - current.began) / 1000;
      state.busy = null;
      state.stage = "";
    }
  }

  /** Whether an analysis can start: a problem is open, nothing runs, and its form is right. */
  function ready(errors, fields) {
    if (!state.problem || state.busy) return false;
    const kept = Object.fromEntries(Object.entries(state.analysisErrors).filter(([field]) => !fields.includes(field)));
    state.analysisErrors = { ...kept, ...errors };
    return Object.keys(errors).length === 0;
  }

  /** The Fisher information and the correlations at the point, with the intervals of the level. */
  async function fisher() {
    if (!ready({}, [])) return false;
    const at = point.value;
    const level = state.analysisSettings.level;
    return analyse("fisher", { point: markRaw(at), level }, () => engine.fisher(at.x, { level }));
  }

  /** The profiles of the chosen parameters at the point, their points shown as they come in. */
  async function profile() {
    if (!state.problem) return false;
    const { options, errors } = profileRequest(state.analysisSettings, state.problem.summary);
    if (!ready(errors, ["profileParameters", "maxPoints"])) return false;
    const at = point.value;
    const progress = markRaw(createProfileProgress({ parameters: options.parameters, maxPoints: options.maxPoints ?? MAX_POINTS }));
    // the objective of the point: of the fit, or of the Fisher information there, else the
    // engine evaluates it first
    const fisherDone = state.analyses.fisher?.status === "done" ? state.analyses.fisher.value : null;
    const minimum = at.objective ?? fisherDone?.objective ?? null;
    const entry = { point: markRaw(at), options: markRaw(options), level: options.alpha, progress, minimum, fraction: 0, version: 0 };
    return analyse("profile", entry, (current) =>
      engine.profile(at.x, options, {
        minimum,
        onStage: (text) => (state.stage = text),
        onMinimum: (minimum) => (current.minimum = minimum),
        onPoints: (points) => {
          takeProfilePoints(progress, points);
          current.fraction = profileFraction(progress);
          current.version += 1;
        },
      }),
    );
  }

  /** The global sensitivity of the chosen outputs over the bounds, its batches shown as they end. */
  async function sensitivity() {
    if (!state.problem) return false;
    const { options, errors } = sensitivityRequest(state.analysisSettings, state.problem.summary);
    if (!ready(errors, ["outputs", "samples"])) return false;
    return analyse("sensitivity", { options: markRaw(options), progress: null }, (current) =>
      engine.sensitivity(options, {
        onStage: (text) => (state.stage = text),
        onProgress: (progress) => (current.progress = progress),
      }),
    );
  }

  function cancel() {
    if (state.busy === "fitting" && state.fit) {
      state.fit.cancelling = true;
      engine.cancel();
    } else if (state.analyses[state.busy]) {
      state.analyses[state.busy].cancelling = true;
      engine.cancel();
    }
  }

  function dismissError() {
    state.error = null;
  }

  return { state, point, openExample, openBenchmark, openUpload, openLinked, fit, fisher, profile, sensitivity, cancel, dismissError, takeSteps };
}
