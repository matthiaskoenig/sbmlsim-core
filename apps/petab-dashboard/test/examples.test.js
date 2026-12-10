// The examples of the dashboard: every one of the index has its folder with its YAML, its README
// and its license, and loads with the files of its folder.

import { existsSync, readdirSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

import { EXAMPLES, exampleFiles } from "../src/core/examples.js";
import { EXAMPLES as DIR } from "./helpers.js";

describe("the examples", () => {
  it("are the folders of examples/, each with its README and license", () => {
    const folders = readdirSync(DIR, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map(({ name }) => name);
    expect(EXAMPLES.map(({ id }) => id).sort()).toEqual(folders.sort());
    for (const { id, yaml } of EXAMPLES) {
      expect(existsSync(path.join(DIR, id, yaml))).toBe(true);
      expect(existsSync(path.join(DIR, id, "README.md"))).toBe(true);
      expect(readdirSync(path.join(DIR, id)).some((name) => /^LICENSE/.test(name))).toBe(true);
    }
  });

  it("load with the files of their folder", async () => {
    const files = await exampleFiles("Perelson_Science1996");
    expect(Object.keys(files).sort()).toEqual(["measurements.tsv", "model.xml", "observables.tsv", "parameters.tsv", "problem.yaml"]);
    expect(files["problem.yaml"]).toMatch(/^format_version: 2/);
    await expect(exampleFiles("nope")).rejects.toThrow(/no example nope/);
  });
});
