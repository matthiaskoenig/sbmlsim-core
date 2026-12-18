// The hybrid problems from the pinned PEtab SciML conformance suite.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { openPetab } from "../petab.mjs";
import { compilerWasm, loaderRuntime } from "./helpers.mjs";

const root = process.env.SBMLSIM_SCIML_SUITE_PATH;

test("PEtab SciML reads binary arrays and evaluates the hybrid problems", { skip: !root }, async () => {
  const compiler = await createCompiler({ compiler: compilerWasm() });
  const runtime = await loaderRuntime();
  for (let k = 1; k <= 39; k++) {
    const id = String(k).padStart(3, "0");
    const dir = path.join(root, "sciml_problem_import", id);
    const files = Object.fromEntries(readdirSync(path.join(dir, "petab")).map((name) =>
      [name, readFileSync(path.join(dir, "petab", name))]));
    const solution = readFileSync(path.join(dir, "solutions.yaml"), "utf8");
    const value = (name) => Number(solution.match(new RegExp(`^${name}:\\s*(\\S+)`, "m"))?.[1]);
    const problem = await openPetab({
      compiler, runtime, files, yaml: "problem.yaml",
      options: { relativeTolerance: 1e-12, absoluteTolerance: 1e-12 },
    });
    try {
      assert.ok(problem.networks.length, id);
      if (id === "001") {
        assert.equal(problem.networks[0].pattern, "rhs");
        assert.equal(problem.networks[0].estimated, 51);
        const point = [...problem.nominal];
        point[3] += 0.001;
        const trained = { ...files, "net1_ps.hdf5": problem.networkArrays(point) };
        const reloaded = await openPetab({ compiler, runtime, files: trained, yaml: "problem.yaml" });
        try {
          assert.deepEqual([...reloaded.nominal], point);
          assert.notEqual(reloaded.identity.digest, problem.identity.digest);
        } finally {
          reloaded.close();
        }
      }
      if (id === "017") {
        const fit = await problem.fit({ maxIterations: 2 });
        assert.ok(Number.isFinite(fit.objective));
      }
      const result = await problem.evaluate();
      const key = Number.isFinite(value("llh")) ? "llh" : "log_posterior";
      const actual = key === "llh" ? result.llh : result.unnormLogPosterior;
      assert.ok(Math.abs(value(key) - actual) < value("tol_" + key), `${id}: ${key} = ${actual}`);
    } finally {
      problem.close();
    }
  }
});
