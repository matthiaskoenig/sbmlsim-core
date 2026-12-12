// @vitest-environment jsdom
// The store of the dashboard with an engine of the test in place of the worker: what a reader
// sees after opening an upload which is no problem, opening an example, fitting it, cancelling a
// fit and changing the tolerances of the integrator.

import { strToU8, zipSync } from "fflate";
import { describe, expect, it } from "vitest";

import { EngineError } from "../src/engine.js";
import { createStore, linkedProblem, problemLink } from "../src/store.js";
import { BOEHM, fakeEngine } from "./helpers.js";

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

  it("opens an example on the page of the problem, with its README, license and reference", async () => {
    const store = createStore({ engine: fakeEngine() });
    store.state.view = "open";
    expect(await store.openExample(BOEHM)).toBe(true);
    const { problem } = store.state;
    expect(store.state.view).toBe("problem");
    expect(problem.readme).toMatch(/^# Boehm_JProteomeRes2014/);
    expect(problem.license).toMatch(/^BSD 3-Clause License/);
    expect(problem.reference).toEqual({ kind: "optimum", llh: -138.2 });
    expect(problemLink(problem)).toBe("?example=Boehm_JProteomeRes2014");
    expect(await store.openExample("no_such_example")).toBe(false);
    expect(store.state.error.message).toBe("there is no example no_such_example");
  });

  it("downloads a problem of the benchmark collection and opens it, saying how far it is", async () => {
    const engine = fakeEngine();
    const requested = [];
    const stages = [];
    const store = createStore({
      engine,
      base: "/sbmlsim-core/petab_app/",
      fetch: async (url) => {
        requested.push(url);
        stages.push(store.state.stage);
        return { ok: true, status: 200, text: async () => `the text of ${url.split("/").at(-1)}` };
      },
    });
    expect(await store.openBenchmark("Bachmann_MSB2011")).toBe(true);
    expect(requested.every((url) => url.startsWith("/sbmlsim-core/petab_app/benchmark/Bachmann_MSB2011/"))).toBe(true);
    expect(stages[0]).toBe("Downloading Bachmann_MSB2011 from this site: 0 of 7 files");
    expect(engine.opened[0].yaml).toBe("problem.yaml");
    expect(Object.keys(engine.opened[0].files)).toContain("experiments.tsv");
    const { problem } = store.state;
    expect(problem).toMatchObject({ source: "benchmark", title: "Bachmann_MSB2011", example: null, readme: null });
    expect(problem.benchmark.id).toBe("Bachmann_MSB2011");
    expect(problem.reference).toEqual({ kind: "nominal", llh: 418.4057, by: "AMICI" });
    expect(problemLink(problem)).toBe("?benchmark=Bachmann_MSB2011");
    expect(store.state.busy).toBeNull();
  });

  it("names a download which fails and opens nothing", async () => {
    const engine = fakeEngine();
    const store = createStore({ engine, fetch: async () => ({ ok: false, status: 404, text: async () => "" }) });
    expect(await store.openBenchmark("Boehm_JProteomeRes2014")).toBe(false);
    expect(store.state.error).toEqual({
      title: "The benchmark problem could not be loaded",
      message: expect.stringMatching(/could not be downloaded from GitHub: HTTP 404$/),
    });
    expect(engine.opened).toHaveLength(0);
    expect(store.state.busy).toBeNull();
    expect(await store.openBenchmark("Froehlich_CellSystems2018")).toBe(false);
    expect(store.state.error.message).toMatch(/no encoding in PEtab v2/);
  });

  it("opens the problem a link of the page names", async () => {
    expect(linkedProblem("?example=hctz_iv")).toEqual({ kind: "example", id: "hctz_iv" });
    expect(linkedProblem("?benchmark=Boehm_JProteomeRes2014&x=1")).toEqual({ kind: "benchmark", id: "Boehm_JProteomeRes2014" });
    expect(linkedProblem("?other=1")).toBeNull();
    expect(problemLink(null)).toBe("");
    expect(problemLink({ source: "upload" })).toBe("");
    const store = createStore({ engine: fakeEngine() });
    expect(await store.openLinked(linkedProblem("?example=Boehm_JProteomeRes2014"))).toBe(true);
    expect(store.state.problem.example.id).toBe(BOEHM);
  });
});
