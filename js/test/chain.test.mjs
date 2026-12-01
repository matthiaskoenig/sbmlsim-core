// The chain of a fold through the JavaScript host: a scan of a model with a discontinuity of its
// math (a root of a `piecewise`) and formulas at changes runs through `runScan` on the engine of
// the page (`loader.mjs`) and on the workers of a pool (`pool.mjs`, `worker.mjs`): every request
// of the chain carries the state of the guard of the roots (`root_guard` of `simulation/1`),
// which the loader reads off the header of the output of `engine.wasm` (`rootGuard` of a table),
// the pool passes from its workers and `scan.mjs` tells the planner, and the result is the one of
// the simulation from the start, bitwise: the twin of the model, which sets the stoichiometry of
// a product by an initial assignment, is no chain (`crates/scan/tests/chain.rs`).

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { createPool } from "../pool.mjs";
import { runScan } from "../scan.mjs";
import { ROOT, compilerWasm, loaderRuntime, nodeWorker, runtimeBytes } from "./helpers.mjs";

const TESTDATA = path.join(ROOT, "testdata", "scan");

/** The kinetic law of the fold model, which the piecewise model doubles at `time >= 4`. */
const LAW = `<apply>
              <times/>
              <ci> k </ci>
              <ci> C </ci>
              <ci> c </ci>
            </apply>`;

/** The fold model whose rate doubles at `time >= 4`, a root at the time of the second change. */
function piecewise() {
  const sbml = readFileSync(path.join(TESTDATA, "models", "scan_fold.xml"), "utf8");
  const law = `<piecewise><piece>${LAW}<apply><lt/><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time"> time </csymbol><cn> 4.0 </cn></apply></piece><otherwise><apply><times/><cn> 2 </cn>${LAW}</apply></otherwise></piecewise>`;
  assert.ok(sbml.includes(LAW));
  return sbml.replace(LAW, law);
}

/** The twin of a model, which the chain does not resume (see the module). */
function twin(sbml) {
  const product = '<speciesReference species="T" stoichiometry="1" constant="true"/>';
  assert.ok(sbml.includes(product));
  return sbml
    .replace(product, '<speciesReference id="st" species="T" stoichiometry="1" constant="true"/>')
    .replace(
      "<listOfRules>",
      '<listOfInitialAssignments><initialAssignment symbol="st"><math xmlns="http://www.w3.org/1998/Math/MathML"><cn> 1 </cn></math></initialAssignment></listOfInitialAssignments><listOfRules>',
    );
}

/** The request of the fixture `fold_nonlinear` with the simulation of an output. */
function request(output) {
  const base = JSON.parse(readFileSync(path.join(TESTDATA, "fold_nonlinear.json"), "utf8")).request;
  return {
    ...base,
    scan: {
      type: "Scan",
      simulation: {
        type: "Simulation",
        time_unit: null,
        start: 0.0,
        end: 6.0,
        preinit_changes: {},
        changes: [
          { times: [2], values: { C: "[C] * [C] / 4" } },
          { times: [4], values: { T: "T * [C]" } },
        ],
        presimulation: null,
        ...output,
        time_shift: 0.0,
      },
      dimensions: [],
    },
  };
}

/** Two results are equal, every value by its bits. */
function sameResult(a, b, label) {
  assert.deepEqual(
    a.variables.map((v) => v.name),
    b.variables.map((v) => v.name).filter((name) => name !== "st"),
    label,
  );
  for (const x of a.variables) {
    const y = b.variables.find((v) => v.name === x.name);
    const bits = (v) => new Uint8Array(v.values.buffer, v.values.byteOffset, v.values.byteLength);
    assert.deepEqual(bits(x), bits(y), `${label}: ${x.name}`);
  }
}

/** A runtime or a pool whose simulations are recorded, the requests as the engine got them. */
function recording(engine, seen) {
  if (engine.instantiate) {
    return {
      instantiate: async (...args) => {
        const instance = await engine.instantiate(...args);
        return new Proxy(instance, {
          get(target, name) {
            if (name === "simulate") {
              return (req) => {
                seen.push(typeof req === "string" ? JSON.parse(req) : req);
                return target.simulate(req);
              };
            }
            const value = Reflect.get(target, name);
            return typeof value === "function" ? value.bind(target) : value;
          },
        });
      },
    };
  }
  return new Proxy(engine, {
    get(target, name) {
      if (name === "simulate") {
        return (key, req, options) => {
          seen.push(typeof req === "string" ? JSON.parse(req) : req);
          return target.simulate(key, req, options);
        };
      }
      const value = Reflect.get(target, name);
      return typeof value === "function" ? value.bind(target) : value;
    },
  });
}

test("a chain of a piecewise model carries the guard of the roots and is the simulation from the start", async () => {
  const compiler = await createCompiler({ compiler: compilerWasm() });
  const model = compiler.compile(piecewise());
  const folded = compiler.compile(twin(piecewise()));
  const runtime = await loaderRuntime();
  const pool = await createPool({ ...runtimeBytes(), workers: 2, createWorker: nodeWorker });
  try {
    for (const [output, label] of [
      [{ times: null, steps: null }, "steps"],
      [{ times: null, steps: 12 }, "times"],
    ]) {
      const req = request(output);
      const expected = await runScan(req, { compiler, runtime, model: folded });
      for (const [engine, host] of [
        [runtime, "runtime"],
        [pool, "pool"],
      ]) {
        const seen = [];
        const options = { compiler, model };
        options[host === "runtime" ? "runtime" : "pool"] = recording(engine, seen);
        const result = await runScan(req, options);
        sameResult(result, expected, `${label} on the ${host}`);
        // the chain: three requests, each with the guard, the last from the second change on
        assert.equal(seen.length, 3, `${label} on the ${host}`);
        assert.ok(seen.every((r) => r.root_guard !== undefined), `${label} on the ${host}`);
        assert.equal(seen[2].start, 4, `${label} on the ${host}`);
        assert.equal(seen[1].root_guard.scale[1], 6, `${label} on the ${host}`);
      }
    }
  } finally {
    pool.close();
  }
});
