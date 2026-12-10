// The settings of the dashboard as the options of `openPetab` and of `problem.fit`: an empty
// field is the default of the engine, a field which is no value of its kind is refused by name.

import { describe, expect, it } from "vitest";

import { advancedFields, changedAdvanced, defaultSettings, fitRequest, openRequest } from "../src/core/settings.js";

describe("the settings of a fit", () => {
  it("give the options of the engine's defaults where the fields are empty", () => {
    const settings = defaultSettings({ cores: 8 });
    expect(settings.workers).toBe(7);
    expect(fitRequest(settings)).toEqual({ options: { starts: 10, seed: 0, algorithm: "trustRegion" }, errors: {} });
    expect(openRequest(settings)).toEqual({ options: {}, errors: {} });
    expect(defaultSettings({ cores: 1 }).workers).toBe(1);
    expect(defaultSettings({ cores: 64 }).workers).toBe(8);
  });

  it("give every field which is set", () => {
    const settings = {
      ...defaultSettings({ cores: 4 }),
      starts: "2",
      seed: "7",
      algorithm: "levenbergMarquardt",
      maxIterations: "50",
      gradientTolerance: "1e-10",
      stepTolerance: "1e-9",
      costTolerance: "0.001",
      maxSeconds: "30",
      relativeTolerance: "1e-6",
      absoluteTolerance: "1e-10",
    };
    expect(fitRequest(settings)).toEqual({
      options: {
        starts: 2,
        seed: 7,
        algorithm: "levenbergMarquardt",
        maxIterations: 50,
        gradientTolerance: 1e-10,
        stepTolerance: 1e-9,
        costTolerance: 0.001,
        maxSeconds: 30,
      },
      errors: {},
    });
    expect(openRequest(settings).options).toEqual({ relativeTolerance: 1e-6, absoluteTolerance: 1e-10 });
  });

  it("give a differential evolution with its population and its polish", () => {
    const settings = {
      ...defaultSettings({ cores: 4 }),
      algorithm: "differentialEvolution",
      population: "20",
      mutation: "0.6",
      crossover: "0.9",
      polish: false,
      evolutionSeed: "3",
    };
    expect(fitRequest(settings).options.algorithm).toEqual({
      differentialEvolution: { seed: 3, population: 20, f: 0.6, cr: 0.9, polish: false },
    });
    const plain = fitRequest({ ...defaultSettings({ cores: 4 }), algorithm: "differentialEvolution" });
    expect(plain.options.algorithm).toEqual({ differentialEvolution: { seed: 0, polish: true } });
  });

  it("give every setting of a differential evolution, the dither of its mutation and its tolerances", () => {
    const settings = {
      ...defaultSettings({ cores: 4 }),
      algorithm: "differentialEvolution",
      ditherLow: "0.3",
      ditherHigh: "1.5",
      evolutionTolerance: "0.001",
      evolutionAbsoluteTolerance: "0",
      costTolerance: "1e-6",
    };
    const { options, errors } = fitRequest(settings);
    expect(errors).toEqual({});
    expect(options.algorithm).toEqual({
      differentialEvolution: { seed: 0, dither: [0.3, 1.5], tol: 0.001, atol: 0, polish: true },
    });
    // the tolerances of the least squares are the ones of the polish
    expect(options.costTolerance).toBe(1e-6);
    // one end of the dither, the default of the other
    expect(fitRequest({ ...settings, ditherHigh: "" }).options.algorithm.differentialEvolution.dither).toEqual([0.3, 1]);
    expect(fitRequest({ ...settings, ditherLow: "" }).options.algorithm.differentialEvolution.dither).toEqual([0.5, 1.5]);
  });

  it("refuse a dither which is no increasing range in [0, 2) and a negative tolerance of the population", () => {
    const evolution = { ...defaultSettings({ cores: 4 }), algorithm: "differentialEvolution" };
    expect(fitRequest({ ...evolution, ditherLow: "1.2", ditherHigh: "0.8" }).errors).toEqual({
      ditherHigh: "a number from the lower end of the dither to 2",
    });
    expect(fitRequest({ ...evolution, ditherLow: "0.8" }).errors).toEqual({});
    expect(fitRequest({ ...evolution, ditherLow: "0.8", ditherHigh: "" }).options.algorithm.differentialEvolution.dither).toEqual([0.8, 1]);
    // the lower end above the default upper end is wrong where it is written
    expect(fitRequest({ ...evolution, ditherLow: "1.2" }).errors).toEqual({ ditherLow: "a number from 0 to the upper end of the dither, 1 by default" });
    expect(fitRequest({ ...evolution, ditherHigh: "2" }).errors.ditherHigh).toMatch(/between 0 and 2/);
    expect(fitRequest({ ...evolution, evolutionTolerance: "-1", evolutionAbsoluteTolerance: "x" }).errors).toEqual({
      evolutionTolerance: "a number of at least 0",
      evolutionAbsoluteTolerance: "a number of at least 0",
    });
    // a fixed factor of the mutation leaves the dither unread, as the engine does
    const fixed = fitRequest({ ...evolution, mutation: "0.6", ditherLow: "1.2", ditherHigh: "0.8" });
    expect(fixed.errors).toEqual({});
    expect(fixed.options.algorithm.differentialEvolution).toEqual({ seed: 0, f: 0.6, polish: true });
    // the settings of an evolution are not read for another optimizer
    expect(fitRequest({ ...evolution, algorithm: "trustRegion", ditherHigh: "7" }).errors).toEqual({});
  });

  it("list the advanced settings of the chosen optimizer and count the ones which are set", () => {
    expect(advancedFields("trustRegion")).toEqual(["costTolerance", "stepTolerance", "gradientTolerance"]);
    expect(advancedFields("levenbergMarquardt")).toEqual(["costTolerance", "stepTolerance", "gradientTolerance"]);
    expect(advancedFields("differentialEvolution")).toEqual([
      "population",
      "evolutionSeed",
      "mutation",
      "ditherLow",
      "ditherHigh",
      "crossover",
      "evolutionTolerance",
      "evolutionAbsoluteTolerance",
      "polish",
      "costTolerance",
      "stepTolerance",
      "gradientTolerance",
    ]);
    const settings = defaultSettings({ cores: 4 });
    expect(changedAdvanced(settings)).toBe(0);
    expect(changedAdvanced({ ...settings, costTolerance: "1e-6", population: "30" })).toBe(1);
    const evolution = { ...settings, algorithm: "differentialEvolution", population: "30", polish: false, evolutionSeed: "0" };
    expect(changedAdvanced(evolution)).toBe(2);
    expect(changedAdvanced({ ...evolution, evolutionSeed: "4" })).toBe(3);
    // the dither of a fixed factor of the mutation is not counted
    expect(changedAdvanced({ ...evolution, mutation: "0.6", ditherLow: "0.2" })).toBe(3);
  });

  it("refuse a field which is no value of its kind, by its name", () => {
    const settings = {
      ...defaultSettings({ cores: 4 }),
      starts: "0",
      seed: "-1",
      maxIterations: "2.5",
      costTolerance: "abc",
      maxSeconds: "-3",
      relativeTolerance: "0",
      workers: "0",
    };
    const { errors } = fitRequest(settings);
    expect(Object.keys(errors).sort()).toEqual(["costTolerance", "maxIterations", "maxSeconds", "seed", "starts", "workers"]);
    expect(errors.starts).toMatch(/whole number of at least 1/);
    expect(errors.costTolerance).toMatch(/positive number/);
    expect(openRequest(settings).errors).toEqual({ relativeTolerance: expect.stringMatching(/positive number/) });
    const mutation = fitRequest({ ...defaultSettings({ cores: 4 }), algorithm: "differentialEvolution", mutation: "2" });
    expect(mutation.errors.mutation).toMatch(/between 0 and 2/);
  });
});
