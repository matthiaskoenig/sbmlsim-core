// The search of a problem: the words of a query, the rows of every table which hold them all,
// the pieces of a text with the words marked, and the debounce of the field.

import { afterEach, describe, expect, it, vi } from "vitest";

import { countMatches, debounce, highlight, matches, searchIndex, searchTables, terms } from "../src/core/search.js";
import { exampleTables } from "./helpers.js";

describe("the search", () => {
  afterEach(() => vi.useRealTimers());

  it("reads a query as its lowered words, without repeats", () => {
    expect(terms("  pSTAT5A   Time pstat5a ")).toEqual(["pstat5a", "time"]);
    expect(terms("")).toEqual([]);
    expect(terms(undefined)).toEqual([]);
  });

  it("keeps the rows of every table which hold every word, in any of their cells", () => {
    const tables = exampleTables("Boehm_JProteomeRes2014");
    const index = searchIndex(tables);
    expect(Object.keys(index)).not.toContain("yaml");
    const found = searchTables(index, terms("pSTAT5A_rel"));
    expect(found.measurements).toHaveLength(16);
    expect(found.observables).toEqual([0]);
    // a word of one cell and a word of another cell of the same row
    const both = searchTables(index, terms("pstat5a_rel 240"));
    expect(both.measurements.map((k) => tables.measurements.rows[k].time)).toEqual(["240.0"]);
    // no row holds a word of no cell
    expect(searchTables(index, terms("pSTAT5A_rel nothing")).measurements).toEqual([]);
    // no words keep every row
    expect(searchTables(index, []).measurements).toHaveLength(48);
  });

  it("does not match across the cells of a row", () => {
    const index = searchIndex({ t: { columns: ["a", "b"], rows: [{ a: "ab", b: "cd" }] } });
    expect(searchTables(index, terms("bc")).t).toEqual([]);
    expect(searchTables(index, terms("AB")).t).toEqual([0]);
  });

  it("searches thousands of rows at once", () => {
    const rows = Array.from({ length: 30000 }, (_, k) => ({ id: `m${k}`, observable: k % 7 === 0 ? "pSTAT" : "tSTAT", time: String(k) }));
    const index = searchIndex({ measurements: { columns: ["id", "observable", "time"], rows } });
    const found = searchTables(index, terms("pstat"));
    expect(found.measurements).toHaveLength(Math.ceil(30000 / 7));
    expect(matches(index.measurements[0], ["pstat", "m0"])).toBe(true);
  });

  it("cuts a text into the pieces which match and the ones between, overlaps merged", () => {
    expect(highlight("pSTAT5A_rel of STAT5A", ["stat5a"])).toEqual([
      { text: "p", match: false },
      { text: "STAT5A", match: true },
      { text: "_rel of ", match: false },
      { text: "STAT5A", match: true },
    ]);
    expect(highlight("abcdef", ["bcd", "cde"])).toEqual([
      { text: "a", match: false },
      { text: "bcde", match: true },
      { text: "f", match: false },
    ]);
    expect(highlight("abc", [])).toEqual([{ text: "abc", match: false }]);
    expect(highlight("", ["a"])).toEqual([]);
    expect(countMatches("a b a", ["a"])).toBe(2);
  });

  it("runs a debounced call once the calls paused, with the last arguments", () => {
    vi.useFakeTimers();
    const calls = [];
    const run = debounce((value) => calls.push(value), 150);
    run("p");
    run("ps");
    vi.advanceTimersByTime(100);
    run("pst");
    vi.advanceTimersByTime(149);
    expect(calls).toEqual([]);
    vi.advanceTimersByTime(1);
    expect(calls).toEqual(["pst"]);
    run("x");
    run.flush();
    expect(calls).toEqual(["pst", "x"]);
    run("y");
    run.cancel();
    vi.advanceTimersByTime(500);
    expect(calls).toEqual(["pst", "x"]);
  });
});
