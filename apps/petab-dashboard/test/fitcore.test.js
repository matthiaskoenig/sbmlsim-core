// The engine side of the dashboard against the runtime of the build and the inline host, as the
// worker of the page runs it: an example opens, fits from two starts with the cost of every
// step, stops when it is cancelled, and an upload which is not a problem of PEtab v2 is refused
// with what is wrong.

import { readFileSync } from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { Worker } from "node:worker_threads";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { openProblem, runFit } from "../src/core/fitcore.js";
import { ROOT, exampleFiles, runtimeDir } from "./helpers.js";

const runtime = runtimeDir();

describe.skipIf(runtime === null)("the fit of the dashboard", () => {
  let core;
  let wasm;
  const opened = [];

  beforeAll(() => {
    const script = readFileSync(path.join(ROOT, "python", "sbmlsim_core", "web", "sbmlsim-core.js"), "utf8");
    vm.runInThisContext(script, { filename: "sbmlsim-core.js" });
    core = globalThis.sbmlsimCore;
    wasm = Object.fromEntries(
      ["engine", "mathlib", "compiler"].map((name) => [name, readFileSync(path.join(runtime, `${name}.wasm`))]),
    );
  });

  afterAll(async () => {
    for (const problem of opened) await problem.close();
  });

  async function open(id, files = exampleFiles(id)) {
    const problem = await openProblem({
      core,
      wasm,
      files,
      yaml: "problem.yaml",
      workers: 2,
      createWorker: () => new Worker(core.WORKER_SOURCE, { eval: true }),
    });
    opened.push(problem);
    return problem;
  }

  it("opens Boehm with its summary and its tables", async () => {
    const { summary, workers } = await open("Boehm_JProteomeRes2014");
    expect(workers).toBe(2);
    expect(summary.measurements).toBe(48);
    expect(summary.parameters.length).toBe(9);
    expect(summary.tables.measurements.rows.length).toBe(48);
    expect(summary.defaults.maxIterations).toBe(100);
  });

  it("fits Perelson from two starts with the cost of every step", async () => {
    const { problem } = await open("Perelson_Science1996");
    const steps = [];
    const result = await runFit({ problem, options: { starts: 2, seed: 1 }, onStep: (step) => steps.push(step) });
    expect(result.runs).toHaveLength(2);
    expect(result.stopped).toBe(false);
    for (const run of result.runs) {
      expect(run.trace.length).toBe(run.iterations + 1);
      expect(run.trace.at(-1)).toBe(run.cost);
    }
    expect(result.best.objective).toBe(Math.min(...result.runs.map(({ objective }) => objective)));
    expect(new Set(steps.map(({ start }) => start))).toEqual(new Set([0, 1]));
    expect(steps.filter(({ done }) => done)).toHaveLength(2);
    expect(steps.some(({ cost }) => typeof cost === "number")).toBe(true);
  });

  it("stops a fit which is cancelled within a second", async () => {
    const { problem } = await open("Boehm_JProteomeRes2014");
    const controller = new AbortController();
    let cancelled = 0;
    const result = await runFit({
      problem,
      options: { starts: 2, seed: 1 },
      signal: controller.signal,
      onStep: ({ step }) => {
        if (step === 2 && cancelled === 0) {
          cancelled = performance.now();
          controller.abort();
        }
      },
    });
    expect(performance.now() - cancelled).toBeLessThan(1000);
    expect(result.stopped).toBe(true);
    expect(result.runs.every(({ status }) => status === "UserRequested")).toBe(true);
  });

  it("names the file a problem lacks, and refuses a problem of PEtab v1", async () => {
    const { "measurements.tsv": _, ...incomplete } = exampleFiles("Perelson_Science1996");
    await expect(open("Perelson_Science1996", incomplete)).rejects.toThrow(/'measurements\.tsv'/);
    const v1 = { ...exampleFiles("Perelson_Science1996"), "problem.yaml": "format_version: 1\nparameter_file: parameters.tsv\n" };
    await expect(open("Perelson_Science1996", v1)).rejects.toThrow(/format version 1.*petab1to2/s);
  });
});
