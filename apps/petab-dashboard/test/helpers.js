// What the tests share: the example problems as `openPetab` gives their tables, read here from
// the files of `examples/` with the reading of the engine (cells trimmed, short rows filled).

import { existsSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const APP = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const ROOT = path.resolve(APP, "..", "..");
export const EXAMPLES = path.join(APP, "examples");

/** The kinds of the tables and the key of their files in the YAML. */
const KINDS = {
  conditions: "condition_files",
  experiments: "experiment_files",
  observables: "observable_files",
  measurements: "measurement_files",
  parameters: "parameter_files",
  mappings: "mapping_files",
};

/** A table of tab separated values as `{ columns, rows }`, every row an object. */
export function tableOf(text) {
  const lines = text.split(/\r?\n/).filter((line) => line.trim() !== "");
  if (lines.length === 0) return { columns: [], rows: [] };
  const columns = lines[0].split("\t").map((cell) => cell.trim());
  const rows = lines.slice(1).map((line) => {
    const cells = line.split("\t");
    return Object.fromEntries(columns.map((column, k) => [column, (cells[k] ?? "").trim()]));
  });
  return { columns, rows };
}

/** The file names of a list of the YAML of an example (`- name` lines under its key). */
function listed(yaml, key) {
  const block = new RegExp(`^${key}:\\s*\\n((?:- .*\\n?)+)`, "m").exec(yaml);
  if (block) return block[1].split("\n").filter(Boolean).map((line) => line.slice(2).trim());
  const inline = new RegExp(`^${key}:\\s*\\[(.*)\\]`, "m").exec(yaml);
  return inline ? inline[1].split(",").map((name) => name.trim()).filter(Boolean) : [];
}

/** The tables of an example, as `problem.tables` gives them. */
export function exampleTables(id) {
  const dir = path.join(EXAMPLES, id);
  const yaml = readFileSync(path.join(dir, "problem.yaml"), "utf8");
  const tables = { yaml: { format_version: "2.0.0" } };
  for (const [kind, key] of Object.entries(KINDS)) {
    const names = listed(yaml, key);
    tables[kind] = names.length === 0 ? { columns: [], rows: [] } : tableOf(readFileSync(path.join(dir, names[0]), "utf8"));
  }
  return tables;
}

/** The files of an example by their names, as text. */
export function exampleFiles(id) {
  const dir = path.join(EXAMPLES, id);
  return Object.fromEntries(
    readdirSync(dir)
      .filter((name) => /\.(ya?ml|tsv|xml)$/.test(name))
      .map((name) => [name, readFileSync(path.join(dir, name), "utf8")]),
  );
}

/** The runtime of the dashboard (`npm run assets`), or `null` when it is not written. */
export function runtimeDir() {
  const dir = process.env.SBMLSIM_CORE_RUNTIME ? process.env.SBMLSIM_CORE_RUNTIME : path.join(APP, "public", "runtime");
  const present = ["engine.wasm", "mathlib.wasm", "compiler.wasm", "plot.wasm"].every((name) => existsSync(path.join(dir, name)));
  if (!present && process.env.PETAB_DASHBOARD_REQUIRE_RUNTIME) {
    throw new Error(`${dir} has no runtime: run 'npm run assets'`);
  }
  return present ? dir : null;
}

export const BOEHM = "Boehm_JProteomeRes2014";

/** An engine which opens every problem as Boehm and fits with the runs it is given. */
export function fakeEngine({ runs = [], steps = [] } = {}) {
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
