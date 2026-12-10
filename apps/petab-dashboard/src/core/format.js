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

/** The text of a value which is no finite number, `null` for a finite one. */
function special(value) {
  if (value === null || value === undefined || value === "") return "–";
  const number = Number(value);
  if (Number.isNaN(number)) return "NaN";
  if (!Number.isFinite(number)) return number > 0 ? "∞" : "−∞";
  return null;
}

/**
 * The format of a column of numbers: every value with the same decimals, which give its largest
 * magnitude `significant` digits, so the column lines up on its decimal point; a column of the
 * very large or very small, or of values over so many decades that those decimals would show
 * a value which is not zero without two significant digits, in exponents of `significant` digits.
 *
 * @param {ArrayLike<number|null>} values the values of the column
 * @param {number} significant the digits of its largest value
 * @returns {(value: number|null) => string} the text of a value of the column
 */
export function columnFormat(values, significant) {
  let largest = 0;
  let smallest = Infinity;
  for (const value of Array.from(values)) {
    if (typeof value === "number" && Number.isFinite(value) && value !== 0) {
      largest = Math.max(largest, Math.abs(value));
      smallest = Math.min(smallest, Math.abs(value));
    }
  }
  const decimals = largest === 0 ? significant - 1 : Math.min(8, Math.max(0, significant - 1 - Math.floor(Math.log10(largest))));
  const exponent = largest >= 1e6 || (largest > 0 && largest < 1e-3) || smallest < 10 ** (1 - decimals);
  return (value) => {
    const text = special(value);
    if (text !== null) return text;
    const number = Number(value);
    if (exponent) return number.toExponential(significant - 1);
    return number.toFixed(decimals);
  };
}

/** A duration in seconds: tenths of a second below a minute, else minutes and seconds. */
export function formatDuration(seconds) {
  if (seconds < 60) return `${Number(seconds.toFixed(1))} s`;
  const minutes = Math.floor(seconds / 60);
  return `${minutes} min ${Math.round(seconds - 60 * minutes)} s`;
}

/**
 * The format of a column of numbers which may span decades: `columnFormat` where its values line
 * up on their decimal point without exponents, else every value of its own magnitude
 * (`formatNumber`), so one value of a large magnitude leaves the others readable.
 *
 * @param {ArrayLike<number|null>} values the values of the column
 * @param {number} significant the digits of its largest value
 * @returns {(value: number|null) => string} the text of a value of the column
 */
export function readableFormat(values, significant) {
  const column = columnFormat(values, significant);
  const exponents = Array.from(values).some((value) => typeof value === "number" && Number.isFinite(value) && column(value).includes("e"));
  return exponents ? (value) => formatNumber(value, significant) : column;
}
