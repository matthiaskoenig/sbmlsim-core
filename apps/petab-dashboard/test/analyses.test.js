// The state logic of the identifiability and the sensitivity: the point the analyses read, the
// progress of a profile from its points and of a sensitivity from its batches, the live input of
// the profiles plot, the requests of the forms and the rows of the tables.

import { describe, expect, it } from "vitest";

import {
  analysisFigure,
  analysisPoint,
  createProfileProgress,
  defaultAnalysisSettings,
  fisherRows,
  liveProfiles,
  morrisRows,
  normalQuantile,
  profileDelta,
  profileFraction,
  profileRequest,
  profileRows,
  sensitivityFraction,
  sensitivityRequest,
  takeProfilePoints,
} from "../src/core/analyses.js";

const SUMMARY = {
  parameters: [
    { id: "k1", nominal: 1, lower: 0.01, upper: 100 },
    { id: "k2", nominal: 2, lower: 0.1, upper: 10 },
  ],
  tables: { observables: { rows: [{ observableId: "obs_a" }, { observableId: "obs_b" }] } },
};

function run(index, objective, x = [1.5, 2.5]) {
  return { index, objective, x };
}

describe("the point of the analyses", () => {
  it("is the nominal point without a fit", () => {
    expect(analysisPoint({ summary: SUMMARY, result: null })).toEqual({ source: "nominal", x: [1, 2], objective: null, run: null, stopped: false });
  });

  it("is the best fit where there is one", () => {
    const best = run(2, 12.5, [3, 4]);
    const result = { best, runs: [run(0, 20), run(1, 15), best], stopped: false };
    expect(analysisPoint({ summary: SUMMARY, result })).toEqual({ source: "fit", x: [3, 4], objective: 12.5, run: 2, stopped: false });
  });

  it("is the best of a stopped fit, which says so", () => {
    const best = run(0, 7, [3, 4]);
    expect(analysisPoint({ summary: SUMMARY, result: { best, runs: [best], stopped: true } })).toMatchObject({ source: "fit", stopped: true });
  });

  it("is the nominal point where every start failed", () => {
    const best = run(0, Number.POSITIVE_INFINITY);
    expect(analysisPoint({ summary: SUMMARY, result: { best, runs: [best], stopped: false } })).toMatchObject({ source: "nominal", x: [1, 2] });
  });
});

describe("the threshold of a profile", () => {
  it("takes the quantiles of the normal distribution", () => {
    expect(normalQuantile(0.975)).toBeCloseTo(1.959964, 6);
    expect(normalQuantile(0.5)).toBeCloseTo(0, 12);
    expect(normalQuantile(0.005)).toBeCloseTo(-2.575829, 6);
  });

  it("rises by the chi-squared quantile of one degree of freedom", () => {
    expect(profileDelta(0.95)).toBeCloseTo(3.841459, 5);
    expect(profileDelta(0.99)).toBeCloseTo(6.634897, 5);
  });
});

/** A point of `onPoint`. */
function point(parameter, upwards, value, objective, scansDone, scans = 4) {
  return { parameter, upwards, value, objective, converged: true, x: new Float64Array([value, 0]), scansDone, scans };
}

describe("the progress of a profile", () => {
  it("is none before a point", () => {
    const progress = createProfileProgress({ parameters: ["k1", "k2"], maxPoints: 10 });
    expect(progress.scans).toBe(4);
    expect(profileFraction(progress)).toBe(0);
  });

  it("fills every scan by its points of the most points", () => {
    const progress = createProfileProgress({ parameters: ["k1", "k2"], maxPoints: 10 });
    takeProfilePoints(progress, [point("k1", false, 0.9, 10, 0), point("k1", true, 1.1, 10, 0), point("k2", false, 1.9, 10, 0)]);
    takeProfilePoints(progress, [point("k1", false, 0.8, 11, 0)]);
    // 2 + 1 + 1 of 4 scans of 10 points
    expect(profileFraction(progress)).toBeCloseTo(4 / 40, 12);
    expect(progress.points).toHaveLength(4);
  });

  it("counts the scans ended, which every point of a batch reports alike", () => {
    const progress = createProfileProgress({ parameters: ["k1", "k2"], maxPoints: 10 });
    // a batch in which the scan down of k1 ended: its points all carry one scan done
    takeProfilePoints(progress, [point("k1", false, 0.5, 13, 1), point("k1", true, 1.1, 10, 1), point("k2", false, 1.9, 10, 1)]);
    expect(profileFraction(progress)).toBeCloseTo(1 / 4, 12);
    takeProfilePoints(progress, [point("k1", true, 1.5, 13, 4), point("k2", false, 1.5, 13, 4), point("k2", true, 2.5, 13, 4)]);
    expect(profileFraction(progress)).toBe(1);
  });

  it("never goes back nor beyond the whole", () => {
    const progress = createProfileProgress({ parameters: ["k1"], maxPoints: 2 });
    const values = [];
    for (let k = 0; k < 5; k += 1) {
      takeProfilePoints(progress, [point("k1", true, 1 + k, 10, 0, 2)]);
      values.push(profileFraction(progress));
    }
    expect(values).toEqual([...values].sort((a, b) => a - b));
    expect(Math.max(...values)).toBeLessThanOrEqual(1);
    expect(values.at(-1)).toBe(0.5);
  });
});

describe("the live profiles", () => {
  it("are the points of each parameter by value with the point between, at the threshold of the lowest objective", () => {
    const progress = createProfileProgress({ parameters: ["k1", "k2"], maxPoints: 10 });
    takeProfilePoints(progress, [point("k1", false, 1.2, 10.5, 0), point("k1", true, 1.8, 10.4, 0), point("k1", false, 0.9, 11, 0)]);
    const input = liveProfiles({ progress, summary: SUMMARY, x: [1.5, 2.5], minimum: 10, level: 0.95 });
    expect(input.level).toBe(0.95);
    expect(input.minimum).toBe(10);
    expect(input.threshold).toBeCloseTo(10 + 3.841459 / 2, 5);
    expect(input.profiles.map(({ parameter }) => parameter)).toEqual(["k1", "k2"]);
    const [k1, k2] = input.profiles;
    expect(k1.values).toEqual([0.9, 1.2, 1.5, 1.8]);
    expect(k1.objectives).toEqual([11, 10.5, 10, 10.4]);
    expect(k1.converged).toEqual([true, true, true, true]);
    expect(k1).toMatchObject({ value: 1.5, objective: 10, lower: 0.01, upper: 100 });
    expect(k1.interval).toBeUndefined();
    // a parameter without a point yet shows its optimum alone
    expect(k2.values).toEqual([2.5]);
  });

  it("read the threshold off a profile which found a lower objective", () => {
    const progress = createProfileProgress({ parameters: ["k1"], maxPoints: 10 });
    takeProfilePoints(progress, [point("k1", true, 1.8, 9, 0, 2)]);
    const input = liveProfiles({ progress, summary: SUMMARY, x: [1.5, 2.5], minimum: 10, level: 0.95 });
    expect(input.threshold).toBeCloseTo(9 + 3.841459 / 2, 5);
  });
});

describe("the progress of a sensitivity", () => {
  it("is the points evaluated of all", () => {
    expect(sensitivityFraction(null)).toBe(0);
    expect(sensitivityFraction({ done: 0, total: 0 })).toBe(0);
    expect(sensitivityFraction({ done: 25, total: 100 })).toBe(0.25);
    expect(sensitivityFraction({ done: 120, total: 100 })).toBe(1);
  });
});

describe("the requests of the forms", () => {
  it("profile every estimated parameter at 95 % with the most points of the engine by default", () => {
    const settings = defaultAnalysisSettings(SUMMARY);
    expect(profileRequest(settings, SUMMARY)).toEqual({ options: { parameters: ["k1", "k2"], alpha: 0.95 }, errors: {} });
  });

  it("profile the chosen parameters with the most points given", () => {
    const settings = { ...defaultAnalysisSettings(SUMMARY), profileParameters: ["k2"], level: 0.68, maxPoints: "12" };
    expect(profileRequest(settings, SUMMARY)).toEqual({ options: { parameters: ["k2"], alpha: 0.68, maxPoints: 12 }, errors: {} });
  });

  it("refuse no parameter and a wrong number of points", () => {
    const settings = { ...defaultAnalysisSettings(SUMMARY), profileParameters: [], maxPoints: "1.5" };
    expect(profileRequest(settings, SUMMARY).errors).toEqual({ profileParameters: "at least one parameter", maxPoints: "a whole number of at least 2" });
  });

  it("run Sobol of the objective with the samples of the engine by default", () => {
    const settings = defaultAnalysisSettings(SUMMARY);
    expect(sensitivityRequest(settings)).toEqual({ options: { method: "sobol", objective: true, observables: [] }, errors: {} });
  });

  it("run Morris of chosen observables with the samples given", () => {
    const settings = { ...defaultAnalysisSettings(SUMMARY), method: "morris", samples: "16", objective: false, observables: ["obs_b"] };
    expect(sensitivityRequest(settings)).toEqual({ options: { method: "morris", samples: 16, objective: false, observables: ["obs_b"] }, errors: {} });
  });

  it("ask for the observables in the order of their table", () => {
    const settings = { ...defaultAnalysisSettings(SUMMARY), observables: ["obs_b", "obs_a"] };
    expect(sensitivityRequest(settings, SUMMARY).options.observables).toEqual(["obs_a", "obs_b"]);
  });

  it("refuse no output and a wrong number of samples", () => {
    const settings = { ...defaultAnalysisSettings(SUMMARY), samples: "0", objective: false, observables: [] };
    expect(sensitivityRequest(settings).errors).toEqual({ outputs: "at least one output", samples: "a whole number of at least 2" });
  });
});

describe("the tables", () => {
  it("give the error and the interval of every parameter, flagging the ones the data do not determine", () => {
    const fisher = {
      parameters: ["k1", "k2", "k3", "k4"],
      x: new Float64Array([1.5, 2.5, 3, 4]),
      scales: ["log10", "lin", "lin", "log10"],
      standardErrors: new Float64Array([0.1, Number.NaN, 40, 2e4]),
      intervals: [new Float64Array([1.2, 1.9]), new Float64Array([Number.NaN, Number.NaN]), new Float64Array([-77, 83]), new Float64Array([0, Infinity])],
    };
    const summary = { parameters: [...SUMMARY.parameters, { id: "k3", nominal: 3, lower: 0, upper: 10 }, { id: "k4", nominal: 4, lower: 1, upper: 10 }] };
    expect(fisherRows(fisher, summary)).toEqual([
      { id: "k1", value: 1.5, scale: "log10", error: 0.1, lower: 1.2, upper: 1.9, status: "determined" },
      { id: "k2", value: 2.5, scale: "lin", error: null, lower: null, upper: null, status: "undetermined" },
      { id: "k3", value: 3, scale: "lin", error: 40, lower: -77, upper: 83, status: "wide" },
      { id: "k4", value: 4, scale: "log10", error: 2e4, lower: 0, upper: Infinity, status: "wide" },
    ]);
  });

  it("give the interval and the identifiability of every profile, an open end as none", () => {
    const answer = {
      profiles: [
        { parameter: "k1", value: 1.5, interval: new Float64Array([1.2, 1.9]), identifiability: "identifiable", values: [1, 2, 3] },
        { parameter: "k2", value: 2.5, interval: [null, 4], identifiability: "non_identifiable_lower", values: [2] },
      ],
    };
    expect(profileRows(answer)).toEqual([
      { id: "k1", value: 1.5, lower: 1.2, upper: 1.9, identifiability: "identifiable", points: 3 },
      { id: "k2", value: 2.5, lower: null, upper: 4, identifiability: "non_identifiable_lower", points: 1 },
    ]);
  });

  it("build a figure, or keep why it could not be built", () => {
    const fitPlots = { correlation: (input) => ({ panels: input.parameters }), profiles: () => { throw new Error("wrong input"); } };
    expect(analysisFigure({ key: "correlation", title: "Correlations", builder: "correlation", input: { parameters: ["k1"] }, fitPlots })).toEqual({
      key: "correlation", title: "Correlations", spec: { panels: ["k1"] }, note: null, error: null,
    });
    expect(analysisFigure({ key: "profiles", title: "Profiles", builder: "profiles", input: {}, fitPlots })).toMatchObject({ spec: null, error: "wrong input" });
  });

  it("give the elementary effects of an output by mu* of the parameters, the largest first", () => {
    const output = { name: "objective", mu: new Float64Array([0.1, -2]), muStar: new Float64Array([0.3, 2.5]), sigma: new Float64Array([0.2, 1]), muStarConf: new Float64Array([0.05, 0.4]) };
    expect(morrisRows(output, ["k1", "k2"])).toEqual([
      { id: "k2", mu: -2, muStar: 2.5, sigma: 1, muStarConf: 0.4 },
      { id: "k1", mu: 0.1, muStar: 0.3, sigma: 0.2, muStarConf: 0.05 },
    ]);
  });
});
