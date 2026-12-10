// An upload as the files of a problem: single files, a folder or a zip, the YAML found and the
// names made relative to it, as the YAML names them.

import { strToU8, zipSync } from "fflate";
import { describe, expect, it } from "vitest";

import { UploadError, problemFiles, readUpload, unzip } from "../src/core/files.js";

const entry = (path, text) => ({ path, data: text });

describe("problemFiles", () => {
  it("takes the files of a folder relative to its YAML and leaves other files out", () => {
    const { files, yaml } = problemFiles([
      entry("Boehm/problem.yaml", "format_version: 2.0.0"),
      entry("Boehm/model.xml", "<sbml/>"),
      entry("Boehm/tables/measurements.tsv", "a\tb"),
      entry("Boehm/README.md", "# notes"),
      entry("Boehm/.hidden.tsv", "x"),
    ]);
    expect(yaml).toBe("problem.yaml");
    expect(Object.keys(files).sort()).toEqual(["model.xml", "problem.yaml", "tables/measurements.tsv"]);
  });

  it("reads bytes as UTF-8", () => {
    const { files } = problemFiles([entry("problem.yaml", strToU8("format_version: 2.0.0 # µ"))]);
    expect(files["problem.yaml"]).toBe("format_version: 2.0.0 # µ");
  });

  it("takes problem.yaml among several YAML files, and refuses to guess otherwise", () => {
    expect(problemFiles([entry("problem.yaml", ""), entry("other.yaml", "")]).yaml).toBe("problem.yaml");
    expect(() => problemFiles([entry("a.yaml", ""), entry("b.yml", "")])).toThrow(/2 YAML files.*a\.yaml, b\.yml/);
  });

  it("says what an upload without a YAML or without any file of PEtab lacks", () => {
    expect(() => problemFiles([entry("measurements.tsv", "")])).toThrow(UploadError);
    expect(() => problemFiles([entry("measurements.tsv", "")])).toThrow(/no YAML file/);
    expect(() => problemFiles([entry("notes.txt", "")])).toThrow(/no file of a PEtab problem/);
  });
});

describe("unzip", () => {
  it("gives the entries of a zip, without the folders and the resource forks of macOS", () => {
    const bytes = zipSync({
      "Perelson/problem.yaml": strToU8("format_version: 2.0.0"),
      "Perelson/model.xml": strToU8("<sbml/>"),
      "__MACOSX/Perelson/._model.xml": strToU8("fork"),
    });
    const entries = unzip(bytes);
    expect(entries.map(({ path }) => path).sort()).toEqual(["Perelson/model.xml", "Perelson/problem.yaml"]);
    const { files, yaml } = problemFiles(entries);
    expect(yaml).toBe("problem.yaml");
    expect(files["model.xml"]).toBe("<sbml/>");
  });

  it("refuses bytes which are no zip", () => {
    expect(() => unzip(strToU8("no zip"))).toThrow(UploadError);
  });
});

describe("readUpload", () => {
  it("reads chosen files, dropped files with their paths and zips, and leaves out the rest", async () => {
    const zip = zipSync({ "inner/problem.yaml": strToU8("format_version: 2.0.0\n") });
    const entries = await readUpload([
      new File(["a\tb\n"], "measurements.tsv"),
      { file: new File(["<sbml/>"], "model.xml"), path: "folder/model.xml" },
      new File([zip], "problem.zip"),
      new File(["x"], "notes.txt"),
    ]);
    expect(entries.map(({ path }) => path)).toEqual(["measurements.tsv", "folder/model.xml", "inner/problem.yaml"]);
    expect(entries[0].data).toBe("a\tb\n");
  });
});
