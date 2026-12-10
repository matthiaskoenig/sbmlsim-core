// The links between the tables of a problem: an id in a cell, whole or inside a formula, goes
// to its definition, and the defining cell of an id goes to every row which uses it.

import { describe, expect, it } from "vitest";

import { buildIndex, cellSegments, resolve, tokens } from "../src/core/links.js";
import { exampleTables } from "./helpers.js";

/** The targets of the linked segments of a cell. */
function targets(index, table, column, value) {
  return cellSegments(index, table, column, value)
    .filter((segment) => segment.target)
    .map(({ text, target }) => [text, target.kind, target.view]);
}

describe("tokens", () => {
  it("splits a formula into identifiers and the rest, numbers being no identifiers", () => {
    expect(tokens("10 ^ noise_1 + 2.5e-3*k_1")).toEqual([
      { text: "10 ^ ", id: false },
      { text: "noise_1", id: true },
      { text: " + 2.5e-3*", id: false },
      { text: "k_1", id: true },
    ]);
    expect(tokens("1e5")).toEqual([{ text: "1e5", id: false }]);
    expect(tokens("")).toEqual([]);
  });
});

describe("the links of Boehm", () => {
  const tables = exampleTables("Boehm_JProteomeRes2014");
  const entities = new Map([
    ["STAT5A", "species"],
    ["pApB", "species"],
    ["specC17", "parameter"],
  ]);
  const index = buildIndex(tables, entities);

  it("links a measurement to its observable and the parameter of its noise", () => {
    expect(targets(index, "measurements", "observableId", "pSTAT5A_rel")).toEqual([
      ["pSTAT5A_rel", "observable", "definition"],
    ]);
    expect(targets(index, "measurements", "noiseParameters", "log10_sd_pSTAT5A_rel")).toEqual([
      ["log10_sd_pSTAT5A_rel", "parameter", "definition"],
    ]);
  });

  it("links the ids inside a formula: entities of the model and placeholders", () => {
    const formula = tables.observables.rows[0].observableFormula;
    const linked = targets(index, "observables", "observableFormula", formula);
    expect(linked).toContainEqual(["STAT5A", "entity", "definition"]);
    // a name of the model which is a parameter of PEtab too is the parameter
    expect(linked).toContainEqual(["specC17", "parameter", "definition"]);
    expect(targets(index, "observables", "noiseFormula", "10 ^ noiseParameter1_pSTAT5A_rel")).toEqual([
      ["noiseParameter1_pSTAT5A_rel", "placeholder", "definition"],
    ]);
  });

  it("links a defining cell to the rows which use the id", () => {
    expect(targets(index, "observables", "observableId", "pSTAT5A_rel")).toEqual([
      ["pSTAT5A_rel", "observable", "uses"],
    ]);
    const uses = resolve(index, { kind: "observable", id: "pSTAT5A_rel", view: "uses" });
    expect(uses.groups.map(({ table }) => table)).toEqual(["measurements"]);
    const rows = uses.groups[0].rows;
    expect(rows.length).toBe(16);
    expect(rows.every((k) => tables.measurements.rows[k].observableId === "pSTAT5A_rel")).toBe(true);
  });

  it("finds every row which uses a parameter, in formulas too", () => {
    const uses = resolve(index, { kind: "parameter", id: "log10_sd_pSTAT5A_rel", view: "uses" });
    expect(uses.groups).toEqual([{ table: "measurements", rows: expect.any(Array) }]);
    expect(uses.groups[0].rows.length).toBe(16);
    // a name column (parameterName) is no use
    const fixed = resolve(index, { kind: "parameter", id: "specC17", view: "uses" });
    expect(fixed.groups).toEqual([{ table: "observables", rows: [0, 1, 2] }]);
    const entity = resolve(index, { kind: "entity", id: "STAT5A", view: "uses" });
    expect(entity.groups).toEqual([{ table: "observables", rows: [0, 2] }]);
  });

  it("resolves a definition to the row of its table", () => {
    const parameter = resolve(index, { kind: "parameter", id: "log10_k_exp_homo", view: "definition" });
    expect(parameter.table).toBe("parameters");
    expect(parameter.rows).toEqual([2]);
    const entity = resolve(index, { kind: "entity", id: "STAT5A", view: "definition" });
    expect(entity.table).toBe("model");
  });

  it("leaves numbers, words of PEtab and unknown names unlinked", () => {
    expect(targets(index, "measurements", "time", "2.5")).toEqual([]);
    expect(targets(index, "observables", "noiseDistribution", "normal")).toEqual([]);
    expect(targets(index, "parameters", "estimate", "true")).toEqual([]);
    expect(cellSegments(index, "measurements", "experimentId", "")).toEqual([]);
  });
});

describe("the links of a problem with experiments and conditions", () => {
  const tables = exampleTables("hctz_iv");
  const index = buildIndex(tables, new Map([["IVDOSE_hctz", "parameter"]]));

  it("links a measurement to its experiment, an experiment to its conditions", () => {
    const experiment = tables.experiments.rows[0].experimentId;
    const condition = tables.experiments.rows[0].conditionId;
    expect(targets(index, "measurements", "experimentId", experiment)).toEqual([[experiment, "experiment", "definition"]]);
    expect(targets(index, "experiments", "conditionId", condition)).toEqual([[condition, "condition", "definition"]]);
    expect(resolve(index, { kind: "condition", id: condition, view: "definition" })).toMatchObject({
      table: "conditions",
      rows: [0],
    });
    // the experiment of a condition and the measurements of an experiment
    expect(resolve(index, { kind: "condition", id: condition, view: "uses" }).groups).toEqual([
      { table: "experiments", rows: [0] },
    ]);
    const measured = resolve(index, { kind: "experiment", id: experiment, view: "uses" }).groups;
    expect(measured.map(({ table }) => table)).toEqual(["measurements"]);
  });

  it("links the target of a condition to the entity of the model", () => {
    expect(targets(index, "conditions", "targetId", "IVDOSE_hctz")).toEqual([["IVDOSE_hctz", "entity", "definition"]]);
  });

  it("links a target which is a parameter of PEtab as well to the entity, else to the parameter", () => {
    const tables = {
      parameters: { columns: ["parameterId"], rows: [{ parameterId: "k1" }, { parameterId: "k2" }] },
      conditions: { columns: ["conditionId", "targetId", "targetValue"], rows: [{ conditionId: "c", targetId: "k1", targetValue: "k2" }] },
    };
    const both = buildIndex(tables, new Map([["k1", "parameter"]]));
    expect(targets(both, "conditions", "targetId", "k1")).toEqual([["k1", "entity", "definition"]]);
    expect(targets(both, "conditions", "targetValue", "k2")).toEqual([["k2", "parameter", "definition"]]);
    expect(targets(buildIndex(tables), "conditions", "targetId", "k1")).toEqual([["k1", "parameter", "definition"]]);
  });
});
