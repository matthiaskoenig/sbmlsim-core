// The native benchmark exports the same requests for browser replay in Node.

import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { median, runBench } from "../bench-core.mjs";
import { createRuntime, STATS_NAMES, toCsv } from "../loader.mjs";
import { ROOT, runCli, runtimeBytes, tempDir } from "./helpers.mjs";

test("the median of an even count is the mean of the middle", () => {
  assert.equal(median([3, 1, 2]), 2);
  assert.equal(median([4, 1, 3, 2]), 2.5);
});

test("Native benchmark requests replay in Node with exact browser reference outputs and counters", async () => {
  const dir = tempDir("sbmlsim-core-bench-");
  const sbml = path.join(ROOT, "bench", "models", "repeated_dose.xml");
  const toml = path.join(dir, "models.toml");
  writeFileSync(
    toml,
    `[models.repeated_dose]\nsource = "test"\nsbml = ${JSON.stringify(sbml)}\nend = 48.0\npoints = 51\n` +
      "relative_tolerance = 1e-6\nabsolute_tolerance = 1e-12\nsteps = true\n",
  );
  const exportDir = path.join(dir, "export");
  const json = path.join(dir, "native.json");
  const quick = ["--rounds", "1", "--reps", "2", "--warmups", "0", "--compile-reps", "1"];
  runCli(["bench", toml, ...quick, "--export", exportDir, "--json", json]);
  const native = JSON.parse(readFileSync(json, "utf8"));
  const manifest = JSON.parse(readFileSync(path.join(exportDir, "bench.json"), "utf8"));
  const node = await runBench({
    host: "node",
    manifest,
    readBytes: async (file) => readFileSync(path.join(exportDir, file)),
    readText: async (file) => readFileSync(path.join(exportDir, file), "utf8"),
    ...runtimeBytes(),
    now: () => performance.now(),
    instantiateReps: 1,
  });
  // the model code of the JIT, the default of the command bench
  assert.equal(native.host, "native-jit");
  const [w] = native.models;
  const [entry] = manifest.models;
  const browser = await createRuntime(runtimeBytes());
  const modelDir = path.join(exportDir, entry.dir);
  const instance = await browser.instantiate(
    readFileSync(path.join(modelDir, "model.wasm")),
    readFileSync(path.join(modelDir, "model.json"), "utf8"),
  );
  const [n] = node.models;
  assert.equal(n.states, w.states);
  assert.equal(n.configs.length, 8);
  for (const [k, config] of n.configs.entries()) {
    const other = w.configs[k];
    assert.deepEqual([config.solver, config.jacobian, config.output], [other.solver, other.jacobian, other.output]);
    assert.deepEqual(Object.keys(config.stats), STATS_NAMES);
    const request = path.join(modelDir, entry.configs[k].request);
    const replay = instance.simulate(readFileSync(request, "utf8"));
    assert.deepEqual(config.stats, instance.stats());
    assert.equal(toCsv(replay), runCli(["simulate", "--browser", modelDir, request]).toString());
    assert.equal(config.n_rows, replay.nRows);
    if (config.output === "times") assert.equal(config.n_rows, other.n_rows);
    assert.ok(other.n_rows > 1 && other.stats.steps > 0);
    assert.equal(other.stats.jacobian_rhs_evals > 0, other.jacobian === "difference");
    assert.ok(config.repeat_bitwise && other.repeat_bitwise);
    assert.ok(config.stats.steps > 0 && config.stats.probe_rhs_evals > 0, JSON.stringify(config.stats));
    // the difference quotient calls the right hand side per color of the pattern
    assert.equal(config.stats.jacobian_rhs_evals > 0, config.jacobian === "difference");
  }
});
