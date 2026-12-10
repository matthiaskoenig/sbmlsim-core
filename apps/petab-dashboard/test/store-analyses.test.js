// @vitest-environment jsdom
// The analyses in the store with an engine of the test: the point the identifiability reads,
// which analyses a new fit and a new problem drop, the live points of a profile and what is
// left of one which was cancelled, the progress of a sensitivity and the refused forms.

import { describe, expect, it } from "vitest";

import { EngineError } from "../src/engine.js";
import { createStore } from "../src/store.js";
import { exampleTables } from "./helpers.js";

const BOEHM = "Boehm_JProteomeRes2014";
const PARAMETERS = [
  { id: "k1", nominal: 1, lower: 0.01, upper: 100 },
  { id: "k2", nominal: 2, lower: 0.1, upper: 10 },
];

const FISHER = {
  parameters: ["k1", "k2"],
  x: new Float64Array([1, 2]),
  scales: ["log10", "log10"],
  objective: 10,
  standardErrors: new Float64Array([0.1, Number.NaN]),
  intervals: [new Float64Array([0.8, 1.2]), new Float64Array([Number.NaN, Number.NaN])],
  correlation: [new Float64Array([1, Number.NaN]), new Float64Array([Number.NaN, 1])],
  rank: 1,
  condition: Infinity,
  level: 0.95,
};

/** An engine which opens every problem with two parameters and answers every analysis. */
function fakeEngine() {
  const engine = {
    opened: [],
    calls: [],
    minima: [],
    cancelled: 0,
    async open(request) {
      engine.opened.push(request);
      const tables = exampleTables(BOEHM);
      return {
        summary: { models: ["model"], measurements: 48, simulations: 1, parameters: PARAMETERS, defaults: {}, tables },
        workers: request.workers,
        fallback: null,
      };
    },
    async fit() {
      const run = { index: 0, x: [3, 4], objective: 5, converged: true, status: "SolverConverged", trace: [6, 5], offset: 0 };
      return { best: run, runs: [run], stopped: false, seconds: 1, evaluation: null };
    },
    async fisher(x, options) {
      engine.calls.push(["fisher", x, options]);
      return { ...FISHER, x: Float64Array.from(x) };
    },
    async profile(x, options, { minimum, onMinimum, onPoints }) {
      engine.calls.push(["profile", x, options]);
      engine.minima.push(minimum);
      onMinimum?.(10);
      onPoints?.([{ parameter: "k1", upwards: true, value: 1.5, objective: 11, converged: true, scansDone: 0, scans: 2 }]);
      return { threshold: 11.92, minimum: 10, level: options.alpha, parameters: ["k1", "k2"], x: Float64Array.from(x), profiles: [] };
    },
    async sensitivity(options, { onProgress }) {
      engine.calls.push(["sensitivity", options]);
      onProgress?.({ done: 10, total: 40, seconds: 1 });
      return { parameters: ["k1", "k2"], method: options.method, evaluations: 40, failed: 2, outputs: [], observables: [] };
    },
    cancel() {
      engine.cancelled += 1;
    },
  };
  return engine;
}

async function opened(engine = fakeEngine()) {
  const store = createStore({ engine });
  await store.openExample(BOEHM);
  return { store, engine };
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("the analyses of the store", () => {
  it("read the nominal point before a fit and the best fit after", async () => {
    const { store, engine } = await opened();
    expect(store.point.value).toMatchObject({ source: "nominal", x: [1, 2] });
    expect(await store.fisher()).toBe(true);
    expect(engine.calls[0]).toEqual(["fisher", [1, 2], { level: 0.95 }]);
    store.state.settings.starts = "1";
    await store.fit();
    expect(store.point.value).toMatchObject({ source: "fit", x: [3, 4], objective: 5 });
    await store.fisher();
    expect(engine.calls[1][1]).toEqual([3, 4]);
  });

  it("drop the Fisher information and the profiles when a new fit replaces the point, and keep the sensitivity", async () => {
    const { store } = await opened();
    await store.fisher();
    await store.profile();
    await store.sensitivity();
    const { analyses } = store.state;
    expect(analyses.fisher.status).toBe("done");
    expect(analyses.profile.status).toBe("done");
    expect(analyses.sensitivity.status).toBe("done");
    store.state.settings.starts = "1";
    await store.fit();
    expect(store.state.analyses.fisher).toBeNull();
    expect(store.state.analyses.profile).toBeNull();
    expect(store.state.analyses.sensitivity.status).toBe("done");
  });

  it("drop every analysis when another problem opens", async () => {
    const { store } = await opened();
    await store.fisher();
    await store.sensitivity();
    store.state.analysisSettings.maxPoints = "7";
    await store.openExample("Perelson_Science1996");
    expect(store.state.analyses).toEqual({ fisher: null, profile: null, sensitivity: null });
    expect(store.state.analysisSettings.maxPoints).toBe("");
  });

  it("keep the settings of the analyses when a fit opens the problem again, and drop the analyses of other tolerances", async () => {
    const { store, engine } = await opened();
    Object.assign(store.state.analysisSettings, { profileParameters: ["k2"], method: "morris" });
    await store.sensitivity();
    store.state.settings.starts = "1";
    store.state.settings.workers = "2";
    await store.fit();
    expect(engine.opened).toHaveLength(2);
    // other workers simulate alike: the sensitivity stays
    expect(store.state.analyses.sensitivity.status).toBe("done");
    store.state.settings.relativeTolerance = "1e-10";
    await store.fit();
    expect(engine.opened).toHaveLength(3);
    expect(store.state.analyses.sensitivity).toBeNull();
    expect(store.state.analysisSettings).toMatchObject({ profileParameters: ["k2"], method: "morris" });
    expect(store.point.value).toMatchObject({ source: "fit" });
  });

  it("open a problem the engine lost again before an analysis, as it was, keeping the fit", async () => {
    const engine = fakeEngine();
    const fisher = engine.fisher;
    engine.fisher = async () => {
      engine.fisher = fisher;
      throw new EngineError("Error", "The worker of the fit stopped", { lost: true });
    };
    const { store } = await opened(engine);
    store.state.settings.starts = "1";
    await store.fit();
    store.state.settings.relativeTolerance = "1e-10";
    expect(await store.fisher()).toBe(false);
    expect(store.state.problem.openedWith).toBeNull();
    expect(await store.fisher()).toBe(true);
    expect(engine.opened).toHaveLength(2);
    // with the tolerances it had, not the ones of the form
    expect(engine.opened[1].options).toEqual(engine.opened[0].options);
    expect(store.point.value).toMatchObject({ source: "fit", x: [3, 4] });
    expect(store.state.busy).toBeNull();
  });

  it("start no analysis without a problem", async () => {
    const store = createStore({ engine: fakeEngine() });
    expect(await store.profile()).toBe(false);
    expect(await store.sensitivity()).toBe(false);
    expect(await store.fisher()).toBe(false);
  });

  it("profile from the objective of the point where it is known: of the fit or of the Fisher information", async () => {
    const { store, engine } = await opened();
    await store.profile();
    await store.fisher();
    await store.profile();
    store.state.settings.starts = "1";
    await store.fit();
    await store.profile();
    expect(engine.minima).toEqual([null, 10, 5]);
  });

  it("profile at the point with the chosen parameters, level and points, and show the points as they come", async () => {
    const { store, engine } = await opened();
    Object.assign(store.state.analysisSettings, { profileParameters: ["k1"], level: 0.9, maxPoints: "4" });
    expect(await store.profile()).toBe(true);
    expect(engine.calls[0]).toEqual(["profile", [1, 2], { parameters: ["k1"], alpha: 0.9, maxPoints: 4 }]);
    const { profile } = store.state.analyses;
    expect(profile.minimum).toBe(10);
    expect(profile.progress.points).toHaveLength(1);
    // one point of four in one scan of two
    expect(profile.fraction).toBeCloseTo(1 / 8, 12);
    expect(profile.value.level).toBe(0.9);
    expect(store.state.busy).toBeNull();
  });

  it("keep the points of a profile which was cancelled, as stopped", async () => {
    const engine = fakeEngine();
    let reject;
    engine.profile = (x, options, { onMinimum, onPoints }) => {
      onMinimum(10);
      onPoints([{ parameter: "k1", upwards: false, value: 0.5, objective: 10.5, converged: true, scansDone: 0, scans: 4 }]);
      return new Promise((_, no) => (reject = no));
    };
    const { store } = await opened(engine);
    const running = store.profile();
    await tick();
    expect(store.state.busy).toBe("profile");
    store.cancel();
    expect(engine.cancelled).toBe(1);
    expect(store.state.analyses.profile.cancelling).toBe(true);
    reject(new EngineError("AbortError", "This operation was aborted"));
    expect(await running).toBe(false);
    expect(store.state.analyses.profile).toMatchObject({ status: "stopped", value: null, error: null });
    expect(store.state.analyses.profile.progress.points).toHaveLength(1);
    expect(store.state.error).toBeNull();
    expect(store.state.busy).toBeNull();
  });

  it("show the refusal of a profile which failed", async () => {
    const engine = fakeEngine();
    engine.profile = async () => {
      throw new EngineError("PetabError", "the simulations of the point of the profiles failed");
    };
    const { store } = await opened(engine);
    expect(await store.profile()).toBe(false);
    expect(store.state.analyses.profile).toMatchObject({ status: "failed", error: "the simulations of the point of the profiles failed" });
  });

  it("follow the progress of a sensitivity and keep its failed points", async () => {
    const { store, engine } = await opened();
    Object.assign(store.state.analysisSettings, { method: "morris", samples: "8", observables: ["pSTAT5A_rel"] });
    expect(await store.sensitivity()).toBe(true);
    expect(engine.calls[0]).toEqual(["sensitivity", { method: "morris", samples: 8, objective: true, observables: ["pSTAT5A_rel"] }]);
    const { sensitivity } = store.state.analyses;
    expect(sensitivity.progress).toEqual({ done: 10, total: 40, seconds: 1 });
    expect(sensitivity.value.failed).toBe(2);
  });

  it("start nothing for a refused form or while the engine is busy", async () => {
    const engine = fakeEngine();
    let finish;
    engine.sensitivity = () => new Promise((resolve) => (finish = resolve));
    const { store } = await opened(engine);
    store.state.analysisSettings.profileParameters = [];
    expect(await store.profile()).toBe(false);
    expect(store.state.analysisErrors.profileParameters).toMatch(/at least one/);
    expect(engine.calls).toHaveLength(0);
    store.state.analysisSettings.profileParameters = ["k1"];
    const running = store.sensitivity();
    await tick();
    expect(await store.profile()).toBe(false);
    expect(await store.fisher()).toBe(false);
    expect(store.state.busy).toBe("sensitivity");
    finish({ parameters: [], method: "sobol", evaluations: 0, failed: 0, outputs: [], observables: [] });
    await running;
  });
});
