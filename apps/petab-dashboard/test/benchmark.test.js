// The problems of the PEtab benchmark collection: the index which `scripts/petab_benchmark.py
// index` writes agrees with the pinned commit and the baseline of the tests in Rust, and a problem
// is downloaded file by file from GitHub or from the conversions beside the page, with errors a
// reader can act on.

import { readFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

import {
  BENCHMARK,
  benchmarkFiles,
  citationOf,
  COLLECTION,
  filesUrl,
  formatBytes,
  referenceLink,
  sourceUrl,
  statusOf,
} from "../src/core/benchmark.js";
import { ROOT } from "./helpers.js";

const baseline = JSON.parse(readFileSync(path.join(ROOT, "crates", "petab", "tests", "data", "benchmark_baseline.json"), "utf8"));
const rust = readFileSync(path.join(ROOT, "crates", "petab", "tests", "benchmark.rs"), "utf8");
const script = readFileSync(path.join(ROOT, "scripts", "petab_benchmark.py"), "utf8");

/** A fetch which answers from texts by URL, failing for the rest as a server or the network does. */
function fakeFetch(texts, { status = 404, offline = false } = {}) {
  const requested = [];
  const fetch = async (url) => {
    requested.push(url);
    if (offline) throw new TypeError("Failed to fetch");
    if (!(url in texts)) return { ok: false, status, text: async () => "" };
    return { ok: true, status: 200, text: async () => texts[url] };
  };
  return { fetch, requested };
}

const entry = (id) => BENCHMARK.find((problem) => problem.id === id);

describe("the index of the benchmark collection", () => {
  it("is of the commit of the tests in Rust and of the download", () => {
    expect(COLLECTION.commit).toBe(baseline.suite_commit);
    expect(rust).toContain(`const COMMIT: &str = "${COLLECTION.commit}";`);
    expect(script).toContain(`COMMIT = "${COLLECTION.commit}"`);
    expect(COLLECTION.repository).toBe("PEtab-dev/petab-benchmark-problems");
  });

  it("lists every problem with its description, model and outcome, in the order of their ids", () => {
    expect(BENCHMARK.length).toBe(baseline.n_cases + 1);
    expect(BENCHMARK.map(({ id }) => id)).toEqual(BENCHMARK.map(({ id }) => id).sort());
    for (const problem of BENCHMARK) {
      expect(problem.description.length).toBeGreaterThan(20);
      expect(Object.keys(problem.model)).toEqual(["species", "reactions", "compartments", "parameters", "events"]);
      expect(["pass", "tolerance", "conversion", "error", "excluded"]).toContain(problem.status);
      if (problem.encoding) {
        expect(problem.files.map(({ name }) => name)).toContain("problem.yaml");
        expect(problem.files.map(({ name }) => name)).not.toContain("simulations.tsv");
        expect(problem.counts.measurements).toBeGreaterThan(0);
      }
    }
  });

  it("marks the problems by their outcome in the tests in Rust, the excluded one not tested", () => {
    for (const [id, failure] of Object.entries(baseline.expected_failures)) {
      expect(entry(id)).toMatchObject({ status: failure.status, reason: failure.reason });
    }
    const passed = BENCHMARK.filter((problem) => problem.status === "pass");
    expect(passed).toHaveLength(baseline.n_passed);
    const froehlich = entry("Froehlich_CellSystems2018");
    expect(froehlich).toMatchObject({ status: "excluded", encoding: null });
    expect(statusOf(froehlich)).toMatchObject({ label: "Not tested", openable: false });
    expect(statusOf(entry("Chen_MSB2009"))).toMatchObject({ label: "Differs", tone: "warn", openable: true });
    expect(statusOf(entry("Boehm_JProteomeRes2014"))).toMatchObject({ label: "Verified", tone: "ok", reason: null, openable: true });
  });

  it("reads the problems the collection has in PEtab v2 from it, the others from their conversion", () => {
    const native = BENCHMARK.filter((problem) => problem.encoding === "collection").map(({ id }) => id);
    expect(native).toEqual(["Boehm_JProteomeRes2014", "Schwen_PONE2014"]);
    const boehm = entry("Boehm_JProteomeRes2014");
    expect(filesUrl(boehm)).toBe(`https://raw.githubusercontent.com/PEtab-dev/petab-benchmark-problems/${COLLECTION.commit}/problems/Boehm_JProteomeRes2014/v2/`);
    expect(sourceUrl(boehm)).toMatch(/\/tree\/c44d5ede[0-9a-f]+\/problems\/Boehm_JProteomeRes2014\/v2$/);
    const bachmann = entry("Bachmann_MSB2011");
    expect(filesUrl(bachmann, "/sbmlsim-core/petab_app/")).toBe("/sbmlsim-core/petab_app/benchmark/Bachmann_MSB2011/");
    expect(filesUrl(bachmann, "./")).toBe("./benchmark/Bachmann_MSB2011/");
    expect(sourceUrl(bachmann)).toMatch(/problems\/Bachmann_MSB2011\/v1$/);
  });
});

describe("a problem of the benchmark collection", () => {
  it("is downloaded file by file, with its progress", async () => {
    const boehm = entry("Boehm_JProteomeRes2014");
    const url = filesUrl(boehm);
    const texts = Object.fromEntries(boehm.files.map(({ name }) => [`${url}${name}`, `the text of ${name}`]));
    const { fetch, requested } = fakeFetch(texts);
    const progress = [];
    const files = await benchmarkFiles(boehm, { fetch, onProgress: (done, total) => progress.push([done, total]) });
    expect(Object.keys(files).sort()).toEqual(boehm.files.map(({ name }) => name).sort());
    expect(files["problem.yaml"]).toBe("the text of problem.yaml");
    expect(requested).toHaveLength(boehm.files.length);
    expect(progress[0]).toEqual([0, boehm.files.length]);
    expect(progress.at(-1)).toEqual([boehm.files.length, boehm.files.length]);
  });

  it("names the file, the place and the status of a download which fails", async () => {
    const boehm = entry("Boehm_JProteomeRes2014");
    await expect(benchmarkFiles(boehm, { fetch: fakeFetch({}, { status: 503 }).fetch })).rejects.toThrow(
      /of Boehm_JProteomeRes2014 could not be downloaded from GitHub: HTTP 503$/,
    );
    await expect(benchmarkFiles(boehm, { fetch: fakeFetch({}, { offline: true }).fetch })).rejects.toThrow(
      /could not be downloaded from GitHub \(Failed to fetch\): is the network on\?/,
    );
    // a build without the conversions says so
    await expect(benchmarkFiles(entry("Bachmann_MSB2011"), { fetch: fakeFetch({}).fetch })).rejects.toThrow(
      /HTTP 404: this build of the dashboard carries no conversions of the collection/,
    );
    await expect(benchmarkFiles(entry("Froehlich_CellSystems2018"), { fetch: fakeFetch({}).fetch })).rejects.toThrow(/no encoding in PEtab v2/);
  });

  it("is cited by its author, journal and year, and its references are links", () => {
    expect(citationOf("Boehm_JProteomeRes2014")).toEqual({ author: "Boehm", journal: "J Proteome Res", year: "2014" });
    expect(citationOf("Okuonghae_ChaosSolitonsFractals2020")).toEqual({ author: "Okuonghae", journal: "Chaos Solitons Fractals", year: "2020" });
    expect(referenceLink("http://identifiers.org/doi/10.1021/pr5006923")).toEqual({ label: "doi:10.1021/pr5006923", href: "https://doi.org/10.1021/pr5006923" });
    expect(referenceLink("https://doi.org/10.1038/s41419-024-07134-2").href).toBe("https://doi.org/10.1038/s41419-024-07134-2");
    expect(referenceLink("http://identifiers.org/pubmed/32322102")).toEqual({ label: "PubMed 32322102", href: "https://pubmed.ncbi.nlm.nih.gov/32322102/" });
    expect(referenceLink("http://identifiers.org/biomodels.db/BIOMD0000000463").label).toBe("BioModels BIOMD0000000463");
    expect(formatBytes(900)).toBe("900 B");
    expect(formatBytes(19_400)).toBe("19 kB");
    expect(formatBytes(2_501_000)).toBe("2.5 MB");
  });
});
