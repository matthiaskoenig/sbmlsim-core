import { describe, expect, it } from "vitest";

import { columnFormat, formatDuration, formatNumber } from "../src/core/format.js";

describe("formatNumber", () => {
  it("shows four significant digits, an exponent for the very large and the very small", () => {
    expect(formatNumber(138.2153)).toBe("138.2");
    expect(formatNumber(-0.000123456)).toBe("-1.235e-4");
    expect(formatNumber(1234567)).toBe("1.235e+6");
    expect(formatNumber(0)).toBe("0");
    expect(formatNumber(2)).toBe("2");
    expect(formatNumber(0.5, 6)).toBe("0.5");
    expect(formatNumber(Number.NaN)).toBe("NaN");
    expect(formatNumber(-Infinity)).toBe("−∞");
    expect(formatNumber(null)).toBe("–");
  });
});

describe("formatDuration", () => {
  it("shows seconds, then minutes and seconds", () => {
    expect(formatDuration(0.4)).toBe("0.4 s");
    expect(formatDuration(12.34)).toBe("12.3 s");
    expect(formatDuration(75)).toBe("1 min 15 s");
  });
});

describe("columnFormat", () => {
  it("gives every value of a column the same decimals, from its largest magnitude", () => {
    const objective = columnFormat([138.2219, 145.76612, 149.524, 249.746], 7);
    expect([138.2219, 145.76612, 149.524, 249.746].map(objective)).toEqual(["138.2219", "145.7661", "149.5240", "249.7460"]);
    const values = columnFormat([-1.5689, -1.786, 4.9901, 0.58568], 5);
    expect([-1.5689, -1.786, 4.9901, 0.58568].map(values)).toEqual(["-1.5689", "-1.7860", "4.9901", "0.5857"]);
    expect(columnFormat([-5, 5], 3)(5)).toBe("5.00");
  });

  it("keeps the values which are no numbers and uses exponents for a column of the very large or small", () => {
    const format = columnFormat([138.2, Infinity, Number.NaN, null], 5);
    expect([138.2, Infinity, Number.NaN, null, -Infinity].map(format)).toEqual(["138.20", "∞", "NaN", "–", "−∞"]);
    const large = columnFormat([3e14, 2e9], 4);
    expect([3e14, 2e9].map(large)).toEqual(["3.000e+14", "2.000e+9"]);
    const small = columnFormat([1e-9, 3e-8], 3);
    expect([1e-9, 3e-8].map(small)).toEqual(["1.00e-9", "3.00e-8"]);
    expect(columnFormat([], 4)(2)).toBe("2.000");
    expect(columnFormat([0, 0], 4)(0)).toBe("0.000");
  });
});
