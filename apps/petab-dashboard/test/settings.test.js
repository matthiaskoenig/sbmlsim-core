// The settings of the dashboard as the options of `openPetab` and of `problem.fit`: an empty
// field is the default of the engine, a field which is no value of its kind is refused by name.

import { describe, expect, it } from "vitest";

import { defaultSettings, fitRequest, openRequest } from "../src/core/settings.js";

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
