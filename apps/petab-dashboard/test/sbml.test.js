// @vitest-environment jsdom
// The ids of a model which the tables of a problem may name, with their kind.

import { describe, expect, it } from "vitest";

import { modelEntities } from "../src/core/sbml.js";
import { exampleFiles } from "./helpers.js";

describe("modelEntities", () => {
  it("lists the compartments, species, parameters and reactions of a model with their names", () => {
    const entities = modelEntities(exampleFiles("Boehm_JProteomeRes2014")["model.xml"]);
    expect(entities.get("STAT5A")).toMatchObject({ kind: "species" });
    expect(entities.get("cyt")).toMatchObject({ kind: "compartment" });
    expect([...entities.values()].some(({ kind }) => kind === "reaction")).toBe(true);
    expect([...entities.values()].some(({ kind }) => kind === "parameter")).toBe(true);
  });

  it("gives no ids of a text which is no SBML", () => {
    expect(modelEntities("no xml").size).toBe(0);
  });
});
