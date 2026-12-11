// @vitest-environment jsdom
// The store of the dashboard with an engine of the test in place of the worker: what a reader
// sees after opening an upload which is no problem, opening an example, fitting it, cancelling a
// fit and changing the tolerances of the integrator.

import { strToU8, zipSync } from "fflate";
import { describe, expect, it } from "vitest";

import { EngineError } from "../src/engine.js";
import { createStore } from "../src/store.js";
import { exampleTables } from "./helpers.js";

const BOEHM = "Boehm_JProteomeRes2014";

/** An engine which opens every problem as Boehm and fits with the runs it is given. */
function fakeEngine({ runs = [], steps = [] } = {}) {
  const engine = {
    opened: [],
    fits: [],
    cancelled: 0,
    async open(request, { onStage }) {
      onStage?.("Reading the problem and compiling its models");
      engine.opened.push(request);
      const tables = exampleTables(BOEHM);
      tables.yaml.model_files = { model: { location: "model.xml", language: "sbml" } };
      return {
        summary: {
          models: ["model"],
          measurements: 48,
          simulations: 1,
          parameters: [{ id: "k", nominal: 1, lower: 0.1, upper: 10 }],
          defaults: { relativeTolerance: 1e-8, absoluteTolerance: 1e-12, fitTolerance: 1e-8, maxIterations: 100 },
          tables,
        },
        workers: request.workers,
        fallback: null,
      };
    },
    async fit(options, { onSteps }) {
      engine.fits.push(options);
      onSteps(steps);
      const result = runs.map((run, index) => ({ index, converged: run.status !== "MaxIter", ...run }));
      const best = result.reduce((a, b) => (b.objective < a.objective ? b : a));
      return { best, runs: result, stopped: result.some(({ status }) => status === "UserRequested"), seconds: 1 };
    },
    cancel() {
      engine.cancelled += 1;
    },
  };
  return engine;
}

const file = (name, text) => new File([text], name);

describe("the store", () => {
  it("names what an upload lacks and does not start the engine", async () => {
    const engine = fakeEngine();
    const store = createStore({ engine });
    const zip = zipSync({ "p/measurements.tsv": strToU8("observableId\n") });
    expect(await store.openUpload([file("p.zip", zip)])).toBe(false);
    expect(store.state.error).toEqual({ title: "The upload is no PEtab problem", message: expect.stringMatching(/no YAML file/) });
    expect(engine.opened).toHaveLength(0);
    expect(store.state.problem).toBeNull();
  });

  it("shows the refusal of the engine of a problem it cannot open", async () => {
    const engine = fakeEngine();
    engine.open = async () => {
      throw new Error("there is no file 'measurements.tsv'");
    };
    const store = createStore({ engine });
    expect(await store.openUpload([file("problem.yaml", "format_version: 2.0.0\n")])).toBe(false);
    expect(store.state.error).toEqual({ title: "The problem could not be opened", message: "there is no file 'measurements.tsv'" });
    expect(store.state.busy).toBeNull();
  });

  it("opens an example with its tables linked to the ids of its model", async () => {
    const store = createStore({ engine: fakeEngine(), cores: 4 });
    expect(await store.openExample(BOEHM)).toBe(true);
    const { problem } = store.state;
    expect(problem.source).toBe("example");
    expect(problem.workers).toBe(3);
    expect(problem.entities.get("STAT5A")).toMatchObject({ kind: "species" });
    expect(problem.index.definitions.observable.has("pSTAT5A_rel")).toBe(true);
    expect(problem.index.tables.model.rows.length).toBe(problem.entities.size);
    // the sd of every observable is a parameter of its noise
    expect([...problem.noise.keys()]).toEqual(["log10_sd_pSTAT5A_rel", "log10_sd_pSTAT5B_rel", "log10_sd_rSTAT5A_rel"]);
  });

  it("follows the steps of a fit and keeps the runs of its result", async () => {
    const steps = [
      { start: 0, step: 1, simulations: 2, seconds: 0.1, iteration: 0, cost: 50, objective: 40, done: false },
      { start: 1, step: 1, simulations: 2, seconds: 0.1, iteration: 0, cost: 30, objective: 20, done: false },
      { start: 1, step: 2, simulations: 4, seconds: 0.2, iteration: 1, cost: 12, objective: 2, done: true },
    ];
    const runs = [
      { objective: 5, offset: 10, status: "UserRequested", trace: [50, 15], iterations: 1, simulations: 4 },
      { objective: 2, offset: 10, status: "RelativeCostTolerance", trace: [30, 12], iterations: 1, simulations: 4 },
    ];
    const engine = fakeEngine({ runs, steps });
    const store = createStore({ engine });
    await store.openExample(BOEHM);
    store.state.settings.starts = "2";
    expect(await store.fit()).toBe(true);
    expect(engine.fits[0]).toMatchObject({ starts: 2, seed: 0, algorithm: "trustRegion" });
    const { fit } = store.state;
    expect(fit.simulations).toEqual([2, 4]);
    expect(fit.best).toBe(1);
    // the objective of every iteration, the cost less the offset of the problem
    expect(fit.traces).toEqual([[40, 5], [20, 2]]);
    // a run which was stopped did not finish
    expect(fit.done).toEqual([false, true]);
    expect(store.state.result.best.index).toBe(1);
    expect(store.state.busy).toBeNull();
  });

  it("refuses a fit of settings which are no values and opens again for new tolerances", async () => {
    const runs = [{ objective: 1, status: "SolverConverged", trace: [2, 1], iterations: 1, simulations: 2 }];
    const engine = fakeEngine({ runs });
    const store = createStore({ engine });
    await store.openExample(BOEHM);
    store.state.settings.starts = "0";
    expect(await store.fit()).toBe(false);
    expect(store.state.errors.starts).toMatch(/at least 1/);
    expect(engine.fits).toHaveLength(0);
    store.state.settings.starts = "1";
    store.state.settings.relativeTolerance = "1e-6";
    expect(await store.fit()).toBe(true);
    expect(engine.opened).toHaveLength(2);
    expect(engine.opened[1].options).toEqual({ relativeTolerance: 1e-6 });
    expect(await store.fit()).toBe(true);
    expect(engine.opened).toHaveLength(2);
  });

  it("keeps the open problem when another is refused, and opens it again after the engine crashed", async () => {
    const runs = [{ objective: 1, status: "SolverConverged", trace: [2, 1], iterations: 1, simulations: 2 }];
    const engine = fakeEngine({ runs });
    const store = createStore({ engine });
    await store.openExample(BOEHM);
    const open = engine.open;
    engine.open = async () => {
      throw new Error("not supported: the format version 1");
    };
    expect(await store.openUpload([file("problem.yaml", "format_version: 1\n")])).toBe(false);
    expect(store.state.problem.example.id).toBe(BOEHM);
    engine.open = open;
    store.state.settings.starts = "1";
    expect(await store.fit()).toBe(true);
    expect(engine.opened).toHaveLength(1);
    // a worker which crashed has no problem open: the next fit opens it again
    engine.fit = async () => {
      throw new EngineError("Error", "The worker of the fit stopped: out of memory", { lost: true });
    };
    expect(await store.fit()).toBe(false);
    engine.fit = fakeEngine({ runs }).fit;
    expect(await store.fit()).toBe(true);
    expect(engine.opened).toHaveLength(2);
  });

  it("opens nothing while a fit runs", async () => {
    let finish;
    const engine = fakeEngine();
    engine.fit = () => new Promise((resolve) => (finish = resolve));
    const store = createStore({ engine });
    await store.openExample(BOEHM);
    store.state.settings.starts = "1";
    const running = store.fit();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(await store.openExample("Perelson_Science1996")).toBe(false);
    expect(store.state.busy).toBe("fitting");
    expect(engine.opened).toHaveLength(1);
    const run = { index: 0, objective: 3, status: "SolverConverged", trace: [4, 3], iterations: 1, simulations: 2 };
    finish({ best: run, runs: [run], stopped: false, seconds: 0.5, evaluation: null });
    await running;
  });

  it("keeps the live trace of a start whose last step failed", () => {
    const store = createStore({ engine: fakeEngine() });
    store.state.fit = { traces: [[]], latest: [null], simulations: [0], done: [false], best: null, seconds: 0, version: 0 };
    store.takeSteps([
      { start: 0, step: 1, simulations: 2, seconds: 0.1, iteration: 0, cost: 9, objective: 8, done: false },
      { start: 0, step: 2, simulations: 4, seconds: 0.2, iteration: 1, cost: 5, objective: 4, done: false },
      { start: 0, step: 3, simulations: 6, seconds: 0.3, iteration: 0, cost: Infinity, objective: Infinity, done: true },
    ]);
    expect(store.state.fit.traces[0]).toEqual([8, 4]);
    expect(store.state.fit.done[0]).toBe(true);
    expect(store.state.fit.latest[0]).toBe(4);
  });

  it("cancels a running fit once", async () => {
    let finish;
    const engine = fakeEngine();
    engine.fit = () => new Promise((resolve) => (finish = resolve));
    const store = createStore({ engine });
    await store.openExample(BOEHM);
    store.state.settings.starts = "1";
    const running = store.fit();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(store.state.busy).toBe("fitting");
    store.cancel();
    expect(store.state.fit.cancelling).toBe(true);
    expect(engine.cancelled).toBe(1);
    const run = { index: 0, objective: 3, status: "UserRequested", trace: [4, 3], iterations: 1, simulations: 2 };
    finish({ best: run, runs: [run], stopped: true, seconds: 0.5 });
    expect(await running).toBe(true);
    expect(store.state.result.stopped).toBe(true);
    store.cancel();
    expect(engine.cancelled).toBe(1);
  });
});
