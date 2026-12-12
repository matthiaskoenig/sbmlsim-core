// The README of a problem as blocks: what the examples use (headings, paragraphs, lists, code,
// tables of GitHub, links), and no HTML or link of another scheme drawn as such.

import { readFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

import { inline, markdown, plainText } from "../src/core/markdown.js";
import { EXAMPLES } from "./helpers.js";

describe("the markdown of a README", () => {
  it("reads headings, paragraphs, lists, quotes, rules and code", () => {
    const blocks = markdown(
      "# Title\n\nA paragraph\nover two lines.\n\n- one\n- two\n  continued\n\n1. first\n2. second\n\n> a quote\n\n---\n\n```bash\nrun it\n```\n\n    indented\n    code\n",
    );
    expect(blocks.map((block) => block.type)).toEqual(["heading", "paragraph", "list", "list", "quote", "rule", "code", "code"]);
    expect(blocks[0]).toMatchObject({ level: 1, inline: [{ kind: "text", text: "Title" }] });
    expect(blocks[1].inline).toEqual([{ kind: "text", text: "A paragraph over two lines." }]);
    expect(blocks[2]).toMatchObject({ ordered: false });
    expect(blocks[2].items.map((item) => item[0].text)).toEqual(["one", "two continued"]);
    expect(blocks[3].ordered).toBe(true);
    expect(blocks[6].text).toBe("run it");
    expect(blocks[7].text).toBe("indented\ncode");
  });

  it("reads the inline code, emphasis and links, ids with underscores as text", () => {
    expect(inline("The `ObservableModel` of **sbmlsim**, *read* as log10_k_phos, [PEtab](https://petab.readthedocs.io)")).toEqual([
      { kind: "text", text: "The " },
      { kind: "code", text: "ObservableModel" },
      { kind: "text", text: " of " },
      { kind: "strong", text: "sbmlsim" },
      { kind: "text", text: ", " },
      { kind: "em", text: "read" },
      { kind: "text", text: " as log10_k_phos, " },
      { kind: "link", text: "PEtab", href: "https://petab.readthedocs.io" },
    ]);
    expect(inline("see https://doi.org/10.1021/pr5006923.")).toEqual([
      { kind: "text", text: "see " },
      { kind: "link", text: "https://doi.org/10.1021/pr5006923", href: "https://doi.org/10.1021/pr5006923" },
      { kind: "text", text: "." },
    ]);
  });

  it("draws HTML as text and links of another scheme as their text", () => {
    const blocks = markdown('<img src=x onerror="alert(1)"> [click](javascript:void) [the export](#the-export)');
    expect(blocks).toHaveLength(1);
    expect(blocks[0].inline.every((piece) => piece.kind === "text")).toBe(true);
    expect(plainText(blocks)).toBe('<img src=x onerror="alert(1)"> click the export');
  });

  it("reads the tables of GitHub, a table without a header too", () => {
    const readme = readFileSync(path.join(EXAMPLES, "midazolam_iv_po", "README.md"), "utf8");
    const table = markdown(readme).find((block) => block.type === "table");
    expect(table.head.every((cell) => cell.length === 0)).toBe(true);
    expect(table.rows[0][0]).toEqual([{ kind: "text", text: "source" }]);
    expect(table.rows.map((row) => row.length)).toEqual(table.rows.map(() => 2));
    expect(plainText([table])).toMatch(/769 measurements of 27 studies/);
  });

  it("reads every README of the examples into blocks with a title", () => {
    for (const id of ["Boehm_JProteomeRes2014", "hctz_iv", "midazolam_iv_po", "tirzepatide_sc"]) {
      const blocks = markdown(readFileSync(path.join(EXAMPLES, id, "README.md"), "utf8"));
      expect(blocks[0]).toMatchObject({ type: "heading", level: 1 });
      expect(blocks.length).toBeGreaterThan(2);
    }
  });
});
