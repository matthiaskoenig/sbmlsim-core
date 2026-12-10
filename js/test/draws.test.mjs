// The draws of distrib in the loader: a model with draws simulates with a seed, the same seed
// gives the same draws, a request without a seed is refused naming the draw, and a stepper
// draws from its own seed.

import assert from "node:assert/strict";
import { before, test } from "node:test";

import { parseJson, stringifyJson } from "../calls.mjs";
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

test("a seed past 2^53 reaches the engine to the bit, as a bigint or as the text of JSON", () => {
  // a child seed of 7: a double holds 10475110756359772160, the nearest to it
  const seed = 10475110756359771709n;
  const index = instance.description.parameters.findIndex((e) => e.id === "p");
  const exact = instance.stepper({ seed }).parameters[index];
  assert.equal(p({ seed }), exact);
  const text = stringifyJson(request({ end: 1, output: { uniform: { steps: 1 } }, selections: ["p"], seed }));
  assert.match(text, /"seed":10475110756359771709\b/);
  assert.equal(instance.simulate(text).values[1], exact);
  const plan = instance.prepare(text);
  assert.equal(instance.simulatePrepared(plan).values[1], exact);
  plan.close();
  assert.notEqual(p({ seed: 10475110756359772160n }), exact);
});

test("the JSON of a seed past 2^53 keeps it, and every other value as JSON.parse and JSON.stringify", () => {
  const text = '{"a":[{"seed":10475110756359771709},{"seed":7}],"s":"\\"seed\\":12345678901234567890","x":1.5}';
  const value = parseJson(text);
  assert.deepEqual(value, { a: [{ seed: 10475110756359771709n }, { seed: 7 }], s: '"seed":12345678901234567890', x: 1.5 });
  assert.equal(stringifyJson(value), text);
  assert.equal(parseJson('{"seed":1000000000000000}').seed, 1e15);
  assert.equal(stringifyJson({ seed: 2n ** 64n - 1n, n: [1, "\u0001u64:2"] }), '{"seed":18446744073709551615,"n":[1,"\\u0001u64:2"]}');
});
