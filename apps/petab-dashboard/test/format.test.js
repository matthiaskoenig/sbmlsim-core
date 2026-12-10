import { describe, expect, it } from "vitest";

import { formatDuration, formatNumber } from "../src/core/format.js";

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
