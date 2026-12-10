// Numbers and durations for a reader.

/**
 * A number with `digits` significant digits, in exponent notation where it is very large or
 * very small; the infinities as their signs, a missing value as a dash.
 */
export function formatNumber(value, digits = 4) {
  if (value === null || value === undefined || value === "") return "–";
  const number = Number(value);
  if (Number.isNaN(number)) return "NaN";
  if (!Number.isFinite(number)) return number > 0 ? "∞" : "−∞";
  if (number === 0) return "0";
  const magnitude = Math.abs(number);
  if (magnitude >= 1e5 || magnitude < 1e-3) {
    const [mantissa, exponent] = number.toExponential(digits - 1).split("e");
    return `${mantissa.replace(/\.?0+$/, "")}e${exponent}`;
  }
  return String(Number(number.toPrecision(digits)));
}

/** A duration in seconds: tenths of a second below a minute, else minutes and seconds. */
export function formatDuration(seconds) {
  if (seconds < 60) return `${Number(seconds.toFixed(1))} s`;
  const minutes = Math.floor(seconds / 60);
  return `${minutes} min ${Math.round(seconds - 60 * minutes)} s`;
}
