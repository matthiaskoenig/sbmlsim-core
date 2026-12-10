// The draws of distrib in the loader: a model with draws simulates with a seed, the same seed
// gives the same draws, a request without a seed is refused naming the draw, and a stepper
// draws from its own seed.

import assert from "node:assert/strict";
import { before, test } from "node:test";

import { EngineError } from "../loader.mjs";
import { compileSbml, loaderRuntime, readModel, request } from "./helpers.mjs";

const MATH = 'xmlns="http://www.w3.org/1998/Math/MathML"';
const UNIFORM =
  '<apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol>' +
  "<cn>2</cn><cn>4</cn></apply>";
const SBML = `<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">
<listOfParameters><parameter id="p" value="0" constant="true"/><parameter id="x" value="1" constant="false"/></listOfParameters>
<listOfInitialAssignments><initialAssignment symbol="p"><math ${MATH}>${UNIFORM}</math></initialAssignment></listOfInitialAssignments>
<listOfRules><rateRule variable="x"><math ${MATH}><apply><minus/><ci>x</ci></apply></math></rateRule></listOfRules>
</model></sbml>`;

let instance;

before(async () => {
  const { wasm, json } = readModel(compileSbml(SBML, "draws"));
  const runtime = await loaderRuntime();
  instance = await runtime.instantiate(wasm, json);
});

/** The value of `p` of a simulation with the fields `fields` of the request. */
function p(fields) {
  const table = instance.simulate(request({ end: 1, output: { uniform: { steps: 1 } }, selections: ["p"], ...fields }));
  return table.values[1];
}

test("the description lists the draws", () => {
  assert.deepEqual(instance.description.draws, ["p__0"]);
});

test("a model with draws simulates with a seed", () => {
  const drawn = p({ seed: 7 });
  assert.ok(drawn > 2 && drawn < 4, `${drawn}`);
  assert.equal(p({ seed: 7 }), drawn);
  assert.notEqual(p({ seed: 8 }), drawn);
});

test("without a seed it is refused", () => {
  const unseeded = request({ end: 1, selections: ["p"] });
  delete unseeded.seed;
  assert.throws(
    () => instance.simulate(unseeded),
    (error) => error instanceof EngineError && error.kind === "request" && /p__0.*seed/.test(error.message),
  );
});

test("a stepper draws from its seed", () => {
  const index = instance.description.parameters.findIndex((e) => e.id === "p");
  assert.equal(instance.stepper({ seed: 7 }).parameters[index], p({ seed: 7 }));
  assert.equal(instance.stepper({ seed: 2n ** 64n - 1n }).parameters[index] > 2, true);
  assert.throws(
    () => instance.stepper(),
    (error) => error instanceof EngineError && /p__0.*seed/.test(error.message),
  );
});
