// The noise parameters of a problem and the standardized residuals of a point: which estimated
// parameters are of the noise (they appear only in the noise of the observables and the
// measurements, or the extension of sbmlsim gives their role), their error group and kind, and
// the residuals `(y - f) / sigma` with the sigma of the evaluation, of the logarithms for a
// log-normal noise.

import { describe, expect, it } from "vitest";

import { measurementGroups, noiseGroups, noiseHint, noiseParameters, standardizedResiduals } from "../src/core/noise.js";
import { exampleTables } from "./helpers.js";

/** A table of rows, with the columns of its first row. */
const table = (rows) => ({ columns: rows.length > 0 ? Object.keys(rows[0]) : [], rows });

/** The tables of a small problem with an error model of sbmlsim: two observables of the group
 * `Cve_a`, one of `Cve_b`, a scale `k` of the model and an offset only of an observable. */
function errorModelTables({ extension = true } = {}) {
  const observable = (id, formula, group) => ({
    observableId: id,
    observableFormula: formula,
    noiseFormula: `(sd_${id} ^ 2 + sigma_s__${group} ^ 2) ^ 0.5`,
    noiseDistribution: "log-normal",
    noisePlaceholders: `sd_${id}`,
  });
  const measurement = (id, measured) => ({
    observableId: id,
    experimentId: "e0",
    time: "1",
    measurement: String(measured),
    observableParameters: "",
    noiseParameters: "0.1",
  });
  const tables = {
    yaml: { format_version: "2.0.0" },
    observables: table([
      observable("a_iv", "Cve_a + offset", "Cve_a"),
      observable("a_po", "Cve_a", "Cve_a"),
      observable("b_iv", "Cve_b", "Cve_b"),
    ]),
    measurements: table([measurement("a_iv", 2), measurement("a_po", 3), measurement("b_iv", 4), measurement("b_iv", 5)]),
    parameters: table(
      ["k", "offset", "sigma_s__Cve_a", "sigma_s__Cve_b"].map((id) => ({ parameterId: id, lowerBound: "0.001", upperBound: "10", nominalValue: "0.1", estimate: "true" })),
    ),
    conditions: table([]),
    experiments: table([]),
    mappings: table([]),
  };
  if (extension) {
    const parameter = (group) => ({ unit: "dimensionless", start_value: 0.1, scale: "LOG10", group, role: "s" });
    const mapping = (id, group) => ({ observable: id, error_model: { kind: "log", bounds: {}, start: {} }, error_group: `[${group}]` });
    tables.yaml.extensions = {
      sbmlsim: {
        parameters: { k: { unit: "1/min", start_value: 1 }, sigma_s__Cve_a: parameter("Cve_a"), sigma_s__Cve_b: parameter("Cve_b") },
        observables: { "S.a_iv": mapping("a_iv", "Cve_a"), "S.a_po": mapping("a_po", "Cve_a"), "S.b_iv": mapping("b_iv", "Cve_b") },
      },
    };
  }
  return tables;
}

/** The ids of a model: `k` is a parameter of it. */
const entities = new Map([
  ["k", { kind: "parameter", name: "" }],
  ["Cve_a", { kind: "species", name: "" }],
  ["Cve_b", { kind: "species", name: "" }],
]);

describe("noiseParameters", () => {
  it("are the parameters of the noise formulas with the group, the role and the kind of the extension of sbmlsim", () => {
    const noise = noiseParameters(errorModelTables(), entities);
    expect([...noise.keys()]).toEqual(["sigma_s__Cve_a", "sigma_s__Cve_b"]);
    expect(noise.get("sigma_s__Cve_a")).toEqual({ id: "sigma_s__Cve_a", group: "Cve_a", role: "s", kind: "log", observables: ["a_iv", "a_po"] });
    expect(noise.get("sigma_s__Cve_b")).toEqual({ id: "sigma_s__Cve_b", group: "Cve_b", role: "s", kind: "log", observables: ["b_iv"] });
  });

  it("are found by their use alone without the extension, with no group, role or kind", () => {
    const noise = noiseParameters(errorModelTables({ extension: false }), entities);
    expect(noise.get("sigma_s__Cve_a")).toEqual({ id: "sigma_s__Cve_a", group: null, role: null, kind: null, observables: ["a_iv", "a_po"] });
    // `k` is of the model, `offset` of an observable
    expect(noise.has("k")).toBe(false);
    expect(noise.has("offset")).toBe(false);
  });

  it("are the parameters of the noise parameters of the measurements: Boehm's sd of every observable", () => {
    const noise = noiseParameters(exampleTables("Boehm_JProteomeRes2014"), new Map());
    expect([...noise.keys()]).toEqual(["log10_sd_pSTAT5A_rel", "log10_sd_pSTAT5B_rel", "log10_sd_rSTAT5A_rel"]);
    expect(noise.get("log10_sd_pSTAT5B_rel")).toEqual({ id: "log10_sd_pSTAT5B_rel", group: null, role: null, kind: null, observables: ["pSTAT5B_rel"] });
  });

  it("are not the parameters which an observable, a condition or the model uses besides the noise", () => {
    const tables = errorModelTables({ extension: false });
    tables.observables.rows[0].noiseFormula = "offset * sigma_s__Cve_a";
    tables.observables.rows[2].observableFormula = "sigma_s__Cve_b * Cve_b";
    expect([...noiseParameters(tables, entities).keys()]).toEqual(["sigma_s__Cve_a"]);
    tables.conditions = table([{ conditionId: "c0", targetId: "Cve_a", targetValue: "2 * sigma_s__Cve_a" }]);
    expect([...noiseParameters(tables, entities).keys()]).toEqual([]);
    // a parameter of the model is never one of the noise
    const tables2 = errorModelTables({ extension: false });
    tables2.observables.rows[0].noiseFormula = "k";
    expect(noiseParameters(tables2, entities).has("k")).toBe(false);
  });

  it("are not the parameters which a mapping maps onto the model, but those it only annotates", () => {
    const tables = errorModelTables({ extension: false });
    tables.mappings = table([{ petabEntityId: "sigma_s__Cve_a", modelEntityId: "" }]);
    expect(noiseParameters(tables, entities).has("sigma_s__Cve_a")).toBe(true);
    tables.mappings = table([{ petabEntityId: "sigma_s__Cve_a", modelEntityId: "k" }]);
    expect(noiseParameters(tables, entities).has("sigma_s__Cve_a")).toBe(false);
  });

  it("are the parameters of a role of the extension, whatever their use", () => {
    const tables = errorModelTables();
    tables.observables.rows[2].observableFormula = "sigma_s__Cve_b * Cve_b";
    expect(noiseParameters(tables, entities).get("sigma_s__Cve_b")).toMatchObject({ group: "Cve_b", role: "s", kind: "log" });
  });

  it("are Perelson's sd of the viral load, a noise parameter of its measurements", () => {
    const noise = noiseParameters(exampleTables("Perelson_Science1996"), new Map());
    expect([...noise.keys()]).toEqual(["sd_task0_model0_perelson1_V"]);
  });

  it("are none of a problem whose noise is numbers", () => {
    const tables = errorModelTables({ extension: false });
    for (const row of tables.observables.rows) row.noiseFormula = "0.5 * 1e-3";
    expect(noiseParameters(tables, entities).size).toBe(0);
  });
});

describe("measurementGroups", () => {
  it("are the error groups of every measurement, of its noise formula and its noise parameters", () => {
    const tables = errorModelTables();
    expect(measurementGroups(tables, noiseParameters(tables, entities))).toEqual(["Cve_a", "Cve_a", "Cve_b", "Cve_b"]);
  });

  it("are the noise parameters themselves without the extension, and none for a fixed noise", () => {
    const tables = errorModelTables({ extension: false });
    tables.observables.rows[2].noiseFormula = "sd_b_iv";
    expect(measurementGroups(tables, noiseParameters(tables, entities))).toEqual(["sigma_s__Cve_a", "sigma_s__Cve_a", null, null]);
    const boehm = exampleTables("Boehm_JProteomeRes2014");
    const groups = measurementGroups(boehm, noiseParameters(boehm, new Map()));
    expect(groups[0]).toBe("log10_sd_pSTAT5A_rel");
    expect(new Set(groups).size).toBe(3);
  });
});

describe("standardizedResiduals", () => {
  const observables = [
    { observableId: "lin", noiseDistribution: "normal" },
    { observableId: "log", noiseDistribution: "log-normal" },
    { observableId: "lap", noiseDistribution: "log-laplace" },
    { observableId: "none", noiseDistribution: "" },
  ];
  const row = (observableId, measurement, extra = {}) => ({ observableId, measurement: String(measurement), ...extra });

  it("are (y - f) / sigma of a normal noise, also of an observable without a distribution", () => {
    const r = standardizedResiduals({
      measurements: [row("lin", 3), row("none", 1), row("unknown", 5)],
      simulated: [2, 2, 4],
      sigma: [0.5, 2, 1],
      observables,
    });
    expect(r).toEqual([2, -0.5, 1]);
  });

  it("are (log y - log f) / sigma of a log-normal and a log-laplace noise, sigma of the logarithm", () => {
    const r = standardizedResiduals({
      measurements: [row("log", Math.E ** 2), row("log", 1), row("lap", 10)],
      simulated: [Math.E, Math.E, 10],
      sigma: [0.5, 0.25, 1],
      observables,
    });
    expect(r[0]).toBeCloseTo(2, 12);
    expect(r[1]).toBeCloseTo(-4, 12);
    expect(r[2]).toBe(0);
  });

  it("are of the standard deviation sqrt(2) sigma of a laplace and a log-laplace noise, whose sigma is the scale", () => {
    const r = standardizedResiduals({
      measurements: [row("lin", 3, { noiseDistribution: "laplace" }), row("lap", Math.E ** 2)],
      simulated: [1, 1],
      sigma: [Math.SQRT2, 1],
      observables,
    });
    expect(r[0]).toBeCloseTo(1, 12);
    expect(r[1]).toBeCloseTo(Math.SQRT2, 12);
  });

  it("take the distribution of a measurement before the one of its observable", () => {
    const r = standardizedResiduals({ measurements: [row("lin", 100, { noiseDistribution: "log-normal" })], simulated: [10], sigma: [Math.LN10], observables });
    expect(r[0]).toBeCloseTo(1, 12);
  });

  it("are NaN where the logarithm, the simulation or the sigma is not there", () => {
    const r = standardizedResiduals({
      measurements: [row("log", 0), row("log", 1), row("lin", 1), row("lin", 1), row("lin", 1)],
      simulated: [1, -1, Number.NaN, 1, 1],
      sigma: [1, 1, 1, 0, Number.NaN],
      observables,
    });
    expect(r.every(Number.isNaN)).toBe(true);
  });

  it("refuse arrays of another length than the measurements", () => {
    expect(() => standardizedResiduals({ measurements: [row("lin", 1)], simulated: [1, 2], sigma: [1], observables })).toThrow(/1 measurements and 2 simulated/);
    expect(() => standardizedResiduals({ measurements: [row("lin", 1)], simulated: [1], sigma: [], observables })).toThrow(/1 measurements and 0 sigmas/);
  });
});

describe("noiseHint", () => {
  it("says what a noise parameter is, as far as it is known", () => {
    expect(noiseHint({ role: "s", kind: "log", group: "Cve_a", observables: ["a_iv", "a_po"] })).toBe(
      "A parameter of the noise of 2 observables: the SD of the logarithm of a log error model, error group Cve_a",
    );
    expect(noiseHint({ role: null, kind: null, group: null, observables: ["pSTAT5A_rel"] })).toBe("A parameter of the noise of one observable");
    expect(noiseHint({ role: "a", kind: null, group: "g", observables: [] })).toBe("A parameter of an error model: the additive SD, error group g");
  });
});

describe("noiseGroups", () => {
  it("summarize the standardized residuals and the values of the noise parameters of every error group", () => {
    const tables = errorModelTables();
    const noise = noiseParameters(tables, entities);
    // ln(y / f) = 0.2, -0.2, 0.1 and 0.3 with sigma 0.2 and 0.1: r = 1, -1, 1, 3
    const simulated = tables.measurements.rows.map(({ measurement }, k) => Number(measurement) / Math.exp([0.2, -0.2, 0.1, 0.3][k]));
    const groups = noiseGroups({
      tables,
      noise,
      evaluation: { simulated, sigma: [0.2, 0.2, 0.1, 0.1] },
      values: new Map([["sigma_s__Cve_a", 0.17], ["sigma_s__Cve_b", 0.05]]),
    });
    expect(groups.map(({ group }) => group)).toEqual(["Cve_a", "Cve_b"]);
    const [a, b] = groups;
    expect(a).toMatchObject({ kind: "log", distribution: "log-normal", observables: 2, n: 2, parameters: [{ id: "sigma_s__Cve_a", role: "s", value: 0.17 }] });
    expect(a.mean).toBeCloseTo(0, 12);
    expect(a.rms).toBeCloseTo(1, 12);
    expect(b).toMatchObject({ observables: 1, n: 2, parameters: [{ id: "sigma_s__Cve_b", role: "s", value: 0.05 }] });
    expect(b.mean).toBeCloseTo(2, 12);
    expect(b.rms).toBeCloseTo(Math.sqrt(5), 12);
  });

  it("count the residuals which are there, and give no groups without noise parameters", () => {
    const tables = errorModelTables();
    const noise = noiseParameters(tables, entities);
    const [a] = noiseGroups({ tables, noise, evaluation: { simulated: [Number.NaN, 3, 4, 5], sigma: [1, 1, 1, 1] }, values: new Map() });
    expect(a).toMatchObject({ n: 1, mean: 0, rms: 0, parameters: [{ id: "sigma_s__Cve_a", role: "s", value: null }] });
    expect(noiseGroups({ tables, noise: new Map(), evaluation: { simulated: [2, 3, 4, 5], sigma: [1, 1, 1, 1] }, values: new Map() })).toEqual([]);
  });
});
