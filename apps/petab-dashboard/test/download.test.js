// The names of the downloads: the words of a title joined by `_`, readable as a file name.

import { describe, expect, it } from "vitest";

import { fileName } from "../src/download.js";

describe("the name of a download", () => {
  it("joins the words of its parts", () => {
    expect(fileName("Boehm 2014, STAT5 dimerization", "waterfall.svg")).toBe("Boehm_2014_STAT5_dimerization-waterfall.svg");
  });

  it("writes a superscript digit as its digit and starts and ends with a word", () => {
    expect(fileName("¹³C-methacetin breath test, oral", "goodness.png")).toBe("13C-methacetin_breath_test_oral-goodness.png");
    expect(fileName("(CO₂)", "runs.tsv")).toBe("CO2-runs.tsv");
  });
});
